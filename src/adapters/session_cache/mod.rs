//! The session cache on the credential store this process chose, or a no-op when
//! `[aws.session_cache]` is disabled.

use crate::adapters::keychain::Dialogs;
use crate::domain::types::CachedSession;
use crate::ports::session_cache::{SessionCache, SessionCacheError};
use std::sync::Arc;

pub struct NoopSessionCache;

#[async_trait::async_trait]
impl SessionCache for NoopSessionCache {
    async fn load(&self, _: &str) -> Result<Option<CachedSession>, SessionCacheError> {
        Ok(None)
    }
    async fn store(&self, _: &str, _: &CachedSession) -> Result<(), SessionCacheError> {
        Ok(())
    }
    async fn remove(&self, _: &str) -> Result<(), SessionCacheError> {
        Ok(())
    }
}

pub mod keyring;

pub fn create_session_cache(enabled: bool, dialogs: Dialogs) -> Arc<dyn SessionCache> {
    if enabled {
        Arc::new(keyring::KeyringSessionCache { dialogs })
    } else {
        Arc::new(NoopSessionCache)
    }
}
