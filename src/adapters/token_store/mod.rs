//! Token store backends: the macOS keychain or opt-in Linux Secret Service, and a file for
//! runtime scenarios (`--features test-fakes` plus `KURAMA_TEST_TOKEN_STORE_FILE`).

use std::sync::Arc;

use crate::ports::token_store::TokenStore;

pub mod keyring;

#[cfg(feature = "test-fakes")]
pub mod file;

/// Test stores take precedence over the platform keyring.
pub fn create_token_store() -> Arc<dyn TokenStore> {
    #[cfg(feature = "test-fakes")]
    if let Some(path) = std::env::var_os("KURAMA_TEST_TOKEN_STORE_FILE") {
        return Arc::new(file::FileTokenStore::new(path.into()));
    }
    Arc::new(keyring::KeyringTokenStore)
}
