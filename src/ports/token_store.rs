//! Token store port: the OAuth token of each `[auth.*]` source, keyed by its
//! name. The macOS keychain or the Linux keyring in production, a file in
//! runtime scenarios.

use async_trait::async_trait;

use crate::domain::types::{NotKept, OAuthToken};
use crate::ports::session_cache::KeychainDenied;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenStoreError {
    #[error("token store backend: {0}")]
    Backend(String),
    #[error("token store backend: {0}")]
    Denied(KeychainDenied),
    /// Nothing is kept in this run; what is asked of the store was not done.
    #[error("the credential store cannot be used: {0}")]
    NotKept(NotKept),
    #[error("invalid token store data")]
    InvalidData,
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TokenStore: Send + Sync {
    async fn load(&self, key: &str) -> Result<Option<OAuthToken>, TokenStoreError>;
    async fn store(&self, key: &str, token: &OAuthToken) -> Result<(), TokenStoreError>;
    async fn remove(&self, key: &str) -> Result<(), TokenStoreError>;
}
