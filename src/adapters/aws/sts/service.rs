//! AWS STS service wrapper
//!
//! This module provides a simple wrapper around the AWS STS client.
//! Implements the `StsOperations` port for dependency injection.

use crate::adapters::aws::config_builder::AwsConfigBuilder;
use crate::adapters::config::Config;
use crate::adapters::config::aws::StsProxy;
use crate::adapters::error::CoreError;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::error_mapping::{StsErrorKind, classify_sts_error};
use crate::domain::types::Profile;
use crate::ports::secret::SecretError;
use crate::ports::sts::{AssumeRoleRequest, StsCredentials, StsError, StsOperations};
use async_trait::async_trait;
use aws_credential_types::provider::error::CredentialsError;
use aws_sdk_sts::{
    Client as StsClient,
    error::{ProvideErrorMetadata, SdkError},
    types::{Credentials as SdkCredentials, PolicyDescriptorType},
};
use tracing::{debug, info, warn};

/// The port's error for a request that failed.
fn map_sdk_error<E, R>(
    error: &SdkError<E, R>,
    resource: &str,
    operation: &str,
    proxy: Option<&StsProxy>,
) -> StsError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
    R: std::fmt::Debug + 'static,
{
    if let Some(error) = unsigned(error) {
        return error;
    }
    map_core_error_to_sts_error(map_sdk_error_to_core_error(
        error, resource, operation, proxy,
    ))
}

/// Why there were no keys to sign the request with, when that is what failed.
/// The SDK reports it as a request it could not dispatch, which reads as the
/// network: no request was sent.
fn unsigned(error: &(dyn std::error::Error + 'static)) -> Option<StsError> {
    std::iter::successors(Some(error), |error| error.source()).find_map(|cause| {
        if let Some(secret) = cause.downcast_ref::<SecretError>() {
            return Some(StsError::KeysUnreadable(secret.to_string()));
        }
        matches!(
            cause.downcast_ref::<CredentialsError>(),
            Some(CredentialsError::CredentialsNotLoaded(_))
        )
        .then_some(StsError::CredentialsMissing)
    })
}

/// Map AWS SDK errors to CoreError with consistent formatting
/// This is a pure function that handles error classification and message building.
/// A request that could not be sent through `[aws] sts_proxy` names it: the
/// proxy is the first thing to check.
fn map_sdk_error_to_core_error<E, R>(
    error: &SdkError<E, R>,
    resource: &str,
    operation: &str,
    proxy: Option<&StsProxy>,
) -> CoreError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
    R: std::fmt::Debug,
{
    match error {
        SdkError::ServiceError(service_err) => {
            let err = service_err.err();
            warn!(
                error_code = ?err.code(),
                error_message = ?err.message(),
                "AWS STS service error"
            );
            CoreError::aws_sdk(format!(
                "Failed to {} '{}': {}: {}",
                operation,
                resource,
                err.code().unwrap_or("Unknown"),
                err.message().unwrap_or("No error message")
            ))
        }
        SdkError::TimeoutError(_) => {
            warn!("{} request timed out", operation);
            CoreError::aws_sdk(format!(
                "Request timeout while {} '{}'",
                operation, resource
            ))
        }
        SdkError::DispatchFailure(dispatch_err) => {
            warn!(error = ?dispatch_err, "Network/dispatch failure");
            match proxy {
                Some(proxy) => CoreError::aws_sdk(format!(
                    "Network error while {} '{}' through [aws] sts_proxy {}: {}; check that the proxy is running and can reach STS",
                    operation,
                    resource,
                    proxy.url(),
                    causes(error)
                )),
                None => CoreError::aws_sdk(format!(
                    "Network error while {} '{}': {}",
                    operation,
                    resource,
                    causes(error)
                )),
            }
        }
        _ => CoreError::aws_sdk(format!(
            "Failed to {} '{}': {}",
            operation,
            resource,
            causes(error)
        )),
    }
}

/// Simple AWS STS service wrapper
pub struct StsService {
    client: StsClient,
    /// The provider the client signs with, kept to hand its keys out: the
    /// STS client's own configuration does not give it back.
    keys: Option<aws_credential_types::provider::SharedCredentialsProvider>,
    /// `[aws] sts_proxy`, which every request of `client` goes through.
    proxy: Option<StsProxy>,
}

impl StsService {
    /// An STS client for the SDK configuration of the selected `profile`: the
    /// 1Password credentials provider for it when the configuration enables
    /// it, and otherwise its `source_profile`, whose keys and region sign.
    /// The selected profile itself is not handed to the SDK without 1Password:
    /// the SDK would assume its role on its own before kurama does. A
    /// profile with no `role_arn` (an IAM user) has no role for the SDK to
    /// assume, so its own keys sign. Whenever the selected profile is the
    /// SDK's, its region is the one kurama read: the SDK drops a section whose
    /// name holds a space.
    pub async fn from_config(kurama_config: &Config, profile: &Profile) -> Self {
        let mut builder = AwsConfigBuilder::new();
        if kurama_config.onepassword.enabled {
            builder = builder
                .with_onepassword(kurama_config.onepassword.clone())
                .with_profile(profile.name())
                .with_region(profile.region_raw());
        } else if let Some(source) = profile.source_profile() {
            builder = builder.with_profile(source);
        } else if !profile.can_assume_role() {
            builder = builder
                .with_profile(profile.name())
                .with_region(profile.region_raw());
        }
        let config = builder.build().await;
        debug!(
            region = ?config.region().map(|r| r.as_ref()),
            endpoint_url = ?config.endpoint_url(),
            onepassword = kurama_config.onepassword.enabled,
            "STS client configured"
        );
        Self::from_sdk_config(&config, kurama_config.aws.sts_proxy.clone())
    }

    /// The STS client of `config`, sending every request through `proxy`
    /// when there is one; without one the client is the SDK's own.
    pub(super) fn from_sdk_config(config: &aws_config::SdkConfig, proxy: Option<StsProxy>) -> Self {
        let mut sts = aws_sdk_sts::config::Builder::from(config);
        if let Some(proxy) = &proxy {
            sts = sts.http_client(super::proxy::build_http_client(proxy));
        }
        Self {
            client: StsClient::from_conf(sts.build()),
            keys: config.credentials_provider(),
            proxy,
        }
    }

    /// Assume role using AWS STS with policy ARNs
    pub async fn assume_role_with_policy_arns(
        &self,
        role_arn: &str,
        session_name: &str,
        duration: Option<u64>,
        mfa_serial: Option<String>,
        mfa_token: Option<String>,
        policy_arns: Option<Vec<String>>,
    ) -> Result<SdkCredentials, StsError> {
        info!(
            role_arn = %role_arn,
            session_name = %session_name,
            duration_seconds = ?duration,
            mfa_required = mfa_serial.is_some(),
            policy_arns_count = policy_arns.as_ref().map(|v| v.len()).unwrap_or(0),
            "Starting AssumeRole request"
        );

        let mut request = self
            .client
            .assume_role()
            .role_arn(role_arn)
            .role_session_name(session_name);

        if let Some(duration) = duration {
            debug!("Setting duration_seconds: {}", duration);
            request = request.duration_seconds(duration as i32);
        }

        if let Some(serial) = mfa_serial {
            if let Some(token) = mfa_token {
                debug!(mfa_serial = %serial, "MFA authentication configured");
                request = request.serial_number(serial).token_code(token);
            } else {
                warn!(mfa_serial = %serial, "MFA token required but not provided");
                return Err(StsError::MfaRequired);
            }
        }

        // Add policy ARNs if provided (for readonly mode)
        if let Some(ref arns) = policy_arns {
            debug!(policy_arns = ?arns, "Adding policy ARNs for session restriction");
            for arn in arns {
                request = request.policy_arns(PolicyDescriptorType::builder().arn(arn).build());
            }
        }

        debug!("Sending AssumeRole request to AWS STS...");

        let response = request.send().await.map_err(|e| {
            warn!(
                role_arn = %role_arn,
                error_type = %std::any::type_name_of_val(&e),
                "AssumeRole request failed"
            );
            map_sdk_error(&e, role_arn, "assume role", self.proxy.as_ref())
        })?;

        let credentials = response.credentials().cloned().ok_or_else(|| {
            warn!("AssumeRole succeeded but no credentials returned");
            StsError::ServiceError("No credentials returned from STS".into())
        })?;

        info!(
            role_arn = %role_arn,
            session_name = %session_name,
            expiration = ?credentials.expiration(),
            "AssumeRole succeeded"
        );

        Ok(credentials)
    }
}

/// Implementation of StsOperations port for StsService
///
/// This allows StsService to be used through the port abstraction,
/// enabling dependency injection and easier testing.
#[async_trait]
impl StsOperations for StsService {
    async fn get_session_token(
        &self,
        request: crate::ports::sts::GetSessionTokenRequest,
    ) -> Result<StsCredentials, StsError> {
        let response = self
            .client
            .get_session_token()
            .serial_number(request.mfa_serial)
            .token_code(request.mfa_token)
            .duration_seconds(request.duration_seconds as i32)
            .send()
            .await
            .map_err(|error| {
                map_sdk_error(
                    &error,
                    "MFA session",
                    "get session token",
                    self.proxy.as_ref(),
                )
            })?;
        response
            .credentials()
            .map(convert_credentials)
            .ok_or_else(|| StsError::ServiceError("No credentials returned from STS".into()))
    }

    async fn assume_role(&self, request: AssumeRoleRequest) -> Result<StsCredentials, StsError> {
        // Override the signer for this call only; GetSessionToken keeps the default provider.
        let session_service = request.source_credentials.as_ref().map(|source| {
            let credentials = aws_credential_types::Credentials::new(
                source.access_key_id.clone(),
                source.secret_access_key.clone(),
                Some(source.session_token.clone()),
                None,
                "kurama-session",
            );
            StsService {
                client: StsClient::from_conf(
                    self.client
                        .config()
                        .to_builder()
                        .credentials_provider(credentials)
                        .build(),
                ),
                keys: None,
                proxy: self.proxy.clone(),
            }
        });
        let (serial, token) = if session_service.is_some() {
            (None, None)
        } else {
            (request.mfa_serial, request.mfa_token)
        };
        let credentials = session_service
            .as_ref()
            .unwrap_or(self)
            .assume_role_with_policy_arns(
                &request.role_arn,
                &request.session_name,
                request.duration_seconds,
                serial,
                token,
                request.policy_arns,
            )
            .await?;

        Ok(convert_credentials(&credentials))
    }

    async fn read_signing_keys(&self) -> Result<crate::domain::Credentials, StsError> {
        use aws_credential_types::provider::ProvideCredentials;
        let provider = self
            .keys
            .as_ref()
            .ok_or_else(|| StsError::CredentialsMissing)?;
        let keys = provider.provide_credentials().await.map_err(|error| {
            debug!(?error, "no provider gave the profile's keys");
            unsigned(&error).unwrap_or_else(|| {
                StsError::ServiceError(format!(
                    "the profile's AWS credentials could not be read: {}",
                    causes(&error)
                ))
            })
        })?;
        Ok(crate::domain::Credentials::new(
            keys.access_key_id().to_string(),
            keys.secret_access_key().to_string(),
            keys.session_token().map(str::to_string),
            keys.expiry().map(crate::domain::types::Timestamp::from),
        ))
    }
}

fn convert_credentials(credentials: &SdkCredentials) -> StsCredentials {
    let expiration = credentials.expiration();
    StsCredentials {
        access_key_id: credentials.access_key_id().to_string(),
        secret_access_key: credentials.secret_access_key().to_string(),
        session_token: credentials.session_token().to_string(),
        expiration: crate::domain::types::Timestamp::from_timestamp(
            expiration.secs(),
            expiration.subsec_nanos(),
        ),
    }
}

/// Uses pure functions from domain layer for error classification
fn map_core_error_to_sts_error(error: CoreError) -> StsError {
    let error_str = error.to_string();
    let error_kind = classify_sts_error(&error_str);

    match error_kind {
        StsErrorKind::MfaRequired => StsError::MfaRequired,
        StsErrorKind::InvalidMfaToken => StsError::InvalidMfaToken,
        StsErrorKind::AccessDenied => StsError::AccessDenied(error_str),
        StsErrorKind::RoleNotFound => StsError::RoleNotFound(error_str),
        StsErrorKind::InvalidCredentials => StsError::InvalidCredentials,
        // `unsigned` tells the last two by their type, before there is a text.
        StsErrorKind::ServiceError
        | StsErrorKind::CredentialsMissing
        | StsErrorKind::KeysUnreadable => StsError::ServiceError(error_str),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod error_mapping_tests {
        use super::*;

        #[test]
        fn maps_mfa_required_error() {
            let error = CoreError::other("MFA required for arn:aws:iam::123456789012:mfa/user");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::MfaRequired));
        }

        #[test]
        fn maps_invalid_mfa_token_error() {
            let error = CoreError::other("Invalid MFA token provided");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::InvalidMfaToken));
        }

        #[test]
        fn maps_access_denied_error() {
            let error = CoreError::aws_sdk("AccessDenied: User is not authorized");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::AccessDenied(_)));
        }

        #[test]
        fn maps_role_not_found_error() {
            let error = CoreError::other("Role not found: TestRole");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::RoleNotFound(_)));
        }

        #[test]
        fn maps_invalid_credentials_error() {
            let error = CoreError::aws_sdk("InvalidClientTokenId: The security token is invalid");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::InvalidCredentials));
        }

        #[test]
        fn maps_signature_mismatch_to_invalid_credentials() {
            let error = CoreError::aws_sdk("SignatureDoesNotMatch: Credential mismatch");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::InvalidCredentials));
        }

        #[test]
        fn maps_generic_error_to_service_error() {
            let error = CoreError::other("Something went wrong");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::ServiceError(_)));
        }

        #[test]
        fn maps_no_such_entity_to_role_not_found() {
            let error = CoreError::aws_sdk("NoSuchEntity: Role does not exist");
            let sts_error = map_core_error_to_sts_error(error);
            assert!(matches!(sts_error, StsError::RoleNotFound(_)));
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
