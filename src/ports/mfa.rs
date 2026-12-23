//! MFA Provider trait
//!
//! Defines the interface for MFA token retrieval.

use async_trait::async_trait;

use super::sts::StsError;

/// Error type for MFA operations
#[derive(Debug, Clone, thiserror::Error)]
pub enum MfaError {
    #[error("MFA token not found for serial: {0}")]
    TokenNotFound(String),

    #[error("MFA provider error: {0}")]
    ProviderError(String),

    /// The keys a request with the code would be signed with: without them a
    /// person is not asked for one.
    #[error(transparent)]
    SigningKeys(StsError),
}

/// Trait for MFA token providers: 1Password (`adapters::auth`) and the person
/// at the terminal (`shell::mfa_prompt`).
///
/// # Example
///
/// ```ignore
/// struct OnePasswordMfaProvider;
///
/// #[async_trait]
/// impl MfaProvider for OnePasswordMfaProvider {
///     async fn get_token(&self, mfa_serial: &str, rejected: bool) -> Result<Option<String>, MfaError> {
///         // Retrieve from 1Password
///     }
/// }
/// ```
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait MfaProvider: Send + Sync {
    /// Get MFA token for the given MFA serial
    ///
    /// # Arguments
    /// * `mfa_serial` - The MFA device serial (ARN)
    /// * `rejected` - AWS did not accept the code this run sent before
    ///
    /// # Returns
    /// * `Ok(Some(token))` - Token retrieved successfully
    /// * `Ok(None)` - Token not available (e.g., not configured, nothing typed)
    /// * `Err(error)` - Error during retrieval
    async fn get_token(&self, mfa_serial: &str, rejected: bool)
    -> Result<Option<String>, MfaError>;
}
