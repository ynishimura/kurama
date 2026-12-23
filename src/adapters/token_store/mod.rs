//! The token store on the credential store this process chose.

use std::sync::Arc;

use crate::ports::token_store::TokenStore;

pub mod keyring;

pub fn create_token_store() -> Arc<dyn TokenStore> {
    Arc::new(keyring::KeyringTokenStore)
}
