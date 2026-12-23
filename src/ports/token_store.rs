//! Token store port: the OAuth token of each `[auth.*]` source, keyed by its
//! name. The macOS keychain or the Linux keyring in production, a file in
//! runtime scenarios.

use async_trait::async_trait;

use crate::domain::types::OAuthToken;
use crate::ports::session_cache::StoreError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", .0.describe("token store", "invalid token store data"))]
pub struct TokenStoreError(pub StoreError);

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TokenStore: Send + Sync {
    async fn load(&self, key: &str) -> Result<Option<OAuthToken>, TokenStoreError>;
    async fn store(&self, key: &str, token: &OAuthToken) -> Result<(), TokenStoreError>;
    async fn remove(&self, key: &str) -> Result<(), TokenStoreError>;
}
