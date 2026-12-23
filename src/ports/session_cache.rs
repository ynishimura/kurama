//! `SessionCache`: where GetSessionToken sessions are kept (the keychain, or a file under `test-fakes`).

use crate::domain::types::{CachedSession, NotKept};
use async_trait::async_trait;

/// macOS refused this build a keychain entry: it grants access per binary
/// signature, and an ad-hoc build is signed with a new hash every time. The
/// session cache and the token store both report it, so the caller can say it
/// once per process instead of once per entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "macOS denied this build access to the keychain entry (error {code}); \
     an ad-hoc build is signed with a new hash every time, so approve it \
     once in a terminal, or install with `cargo xtask install-signed` so \
     the signature stops changing"
)]
pub struct KeychainDenied {
    pub code: i32,
}

/// Why the credential store did not do what it was asked. It keeps the
/// sessions and the tokens, and the error of each has its own words and code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Backend(String),
    Denied(KeychainDenied),
    /// Nothing is kept in this run.
    NotKept(NotKept),
    /// The value is longer than the bytes the Linux desktop keyring takes.
    TooLong(usize),
    InvalidData,
}

impl From<NotKept> for StoreError {
    fn from(reason: NotKept) -> Self {
        Self::NotKept(reason)
    }
}

impl StoreError {
    /// The failure of the `store` in a sentence; `invalid` is the one for
    /// data that is not kurama's.
    pub(super) fn describe(&self, store: &str, invalid: &str) -> String {
        match self {
            Self::Backend(message) => format!("{store} backend: {message}"),
            Self::Denied(denied) => format!("{store} backend: {denied}"),
            Self::NotKept(reason) => format!("the credential store cannot be used: {reason}"),
            Self::TooLong(limit) => format!(
                "the credential is longer than the {limit} bytes the Linux desktop keyring takes"
            ),
            Self::InvalidData => invalid.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", .0.describe("Session cache", "Invalid session cache data"))]
pub struct SessionCacheError(pub StoreError);

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait SessionCache: Send + Sync {
    async fn load(&self, key: &str) -> Result<Option<CachedSession>, SessionCacheError>;
    async fn store(&self, key: &str, session: &CachedSession) -> Result<(), SessionCacheError>;
    async fn remove(&self, key: &str) -> Result<(), SessionCacheError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::TokenStoreError;

    /// One reason of the store, in the words of what it was asked to keep.
    #[test]
    fn a_store_failure_is_worded_for_sessions_or_for_tokens() {
        let words = |error: StoreError| {
            [
                SessionCacheError(error.clone()).to_string(),
                TokenStoreError(error).to_string(),
            ]
        };
        assert_eq!(
            words(StoreError::Backend("locked".into())),
            [
                "Session cache backend: locked",
                "token store backend: locked"
            ]
        );
        let denied = KeychainDenied { code: -25293 };
        assert_eq!(
            words(StoreError::Denied(denied)),
            [
                format!("Session cache backend: {denied}"),
                format!("token store backend: {denied}")
            ]
        );
        assert_eq!(
            words(StoreError::InvalidData),
            ["Invalid session cache data", "invalid token store data"]
        );
    }
}
