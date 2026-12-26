//! Token store in the chosen credential store, service `kurama-token`, keyed by the
//! `[auth.*]` source name.

use crate::adapters::credential_store;
use crate::adapters::keychain::Dialogs;
use crate::domain::types::OAuthToken;
use crate::ports::token_store::{TokenStore, TokenStoreError};

const SERVICE: &str = "kurama-token";

pub struct KeyringTokenStore {
    /// Of `load`.
    pub dialogs: Dialogs,
}

#[async_trait::async_trait]
impl TokenStore for KeyringTokenStore {
    async fn load(&self, key: &str) -> Result<Option<OAuthToken>, TokenStoreError> {
        credential_store::load_json(SERVICE, key, self.dialogs).map_err(TokenStoreError)
    }
    async fn store(&self, key: &str, token: &OAuthToken) -> Result<(), TokenStoreError> {
        credential_store::store_json(SERVICE, key, token).map_err(TokenStoreError)
    }
    async fn remove(&self, key: &str) -> Result<(), TokenStoreError> {
        credential_store::remove(SERVICE, key).map_err(TokenStoreError)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_password_decodes_a_token() {
        let token: OAuthToken =
            serde_json::from_str(r#"{"access_token":"at","refresh_token":"rt"}"#).unwrap();
        assert_eq!(token.access_token, "at");
        assert_eq!(token.refresh_token.as_deref(), Some("rt"));
    }
}
