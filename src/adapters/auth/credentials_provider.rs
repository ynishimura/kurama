//! 1Password AWS Credentials Provider
//!
//! This module provides a custom AWS credentials provider that retrieves
//! credentials from 1Password.

use super::onepassword::OnePasswordManager;
use crate::adapters::config::OnePasswordConfig;
use crate::ports::secret::SecretError;
use aws_credential_types::{
    Credentials,
    provider::{self, ProvideCredentials, error::CredentialsError, future},
};
use tracing::info;

/// A credentials provider that retrieves AWS credentials from 1Password
#[derive(Debug, Clone)]
pub struct OnePasswordCredentialsProvider {
    config: OnePasswordConfig,
    item_name: String,
}

impl OnePasswordCredentialsProvider {
    /// Create a new 1Password credentials provider
    pub fn new(config: OnePasswordConfig, item_name: String) -> Self {
        Self { config, item_name }
    }

    /// Get credentials from 1Password
    async fn get_credentials_internal(&self) -> provider::Result {
        info!(
            item_name = %self.item_name,
            "Fetching AWS credentials from 1Password"
        );

        let manager = OnePasswordManager::new(self.config.clone());

        match manager.get_aws_credentials(&self.item_name).await {
            Ok(creds) => {
                // アクセスキーの先頭4文字のみ表示（セキュリティのため）
                let masked_access_key = if creds.access_key_id.len() > 4 {
                    format!("{}...", &creds.access_key_id[..4])
                } else {
                    "****".to_string()
                };
                info!(
                    item_name = %self.item_name,
                    access_key_id = %masked_access_key,
                    "Successfully retrieved AWS credentials from 1Password"
                );

                Ok(Credentials::new(
                    creds.access_key_id,
                    creds.secret_access_key,
                    None, // No session token for static credentials
                    None, // No expiration for static credentials
                    "1password",
                ))
            }
            // The item is configured, so the keys are not missing: a person
            // has to sign in, or correct the item.
            Err(error) => Err(CredentialsError::provider_error(
                SecretError::needs_a_person(error.to_string()),
            )),
        }
    }
}

impl ProvideCredentials for OnePasswordCredentialsProvider {
    fn provide_credentials<'a>(&'a self) -> future::ProvideCredentials<'a>
    where
        Self: 'a,
    {
        future::ProvideCredentials::new(self.get_credentials_internal())
    }
}
