//! Session cache backends: the macOS keychain or opt-in Linux Secret Service, one that
//! keeps nothing when caching is disabled, and a file for runtime scenarios
//! (`--features test-fakes` plus `KURAMA_TEST_SESSION_CACHE_FILE`).

use crate::domain::types::{CachedSession, NotKept};
use crate::ports::session_cache::{SessionCache, SessionCacheError};
use std::sync::Arc;

/// `[aws.session_cache] enabled = false`.
pub struct DisabledSessionCache;

#[async_trait::async_trait]
impl SessionCache for DisabledSessionCache {
    async fn load(&self, _: &str) -> Result<Option<CachedSession>, SessionCacheError> {
        Err(SessionCacheError::NotKept(NotKept::Disabled))
    }
    async fn store(&self, _: &str, _: &CachedSession) -> Result<(), SessionCacheError> {
        Err(SessionCacheError::NotKept(NotKept::Disabled))
    }
    async fn remove(&self, _: &str) -> Result<(), SessionCacheError> {
        Ok(())
    }
}

pub mod keyring;

#[cfg(feature = "test-fakes")]
pub mod file;

/// Test stores take precedence over the platform keyring.
pub fn create_session_cache(enabled: bool) -> Arc<dyn SessionCache> {
    if !enabled {
        return Arc::new(DisabledSessionCache);
    }
    #[cfg(feature = "test-fakes")]
    if let Some(path) = std::env::var_os("KURAMA_TEST_SESSION_CACHE_FILE") {
        return Arc::new(file::FileSessionCache::new(path.into()));
    }
    Arc::new(keyring::KeyringSessionCache)
}
