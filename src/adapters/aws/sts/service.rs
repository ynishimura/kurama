//! AWS STS service wrapper
//!
//! This module provides a simple wrapper around the AWS STS client.
//! Implements the `StsOperations` port for dependency injection.

use super::signing_keys::ReadOnce;
use crate::adapters::auth::OnePasswordCredentialsProvider;
use crate::adapters::aws::config_builder::AwsConfigBuilder;
use crate::adapters::aws::sdk_files::read_sdk_files;
use crate::adapters::config::aws::StsProxy;
use crate::adapters::config::{Config, Signer};
use crate::adapters::error::CoreError;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::error_mapping::{StsErrorKind, classify_sts_error};
use crate::domain::functions::profile_status::SsoLogin;
use crate::domain::functions::source_readiness::SigningKeys;
use crate::domain::types::Profile;
use crate::ports::secret::SecretError;
use crate::ports::sts::{AssumeRoleRequest, StsCredentials, StsError, StsOperations};
use async_trait::async_trait;
use aws_credential_types::provider::SharedCredentialsProvider;
use aws_credential_types::provider::error::CredentialsError;
use aws_sdk_sts::{
    Client as StsClient,
    error::{ErrorMetadata, ProvideErrorMetadata, SdkError},
    operation::assume_role::AssumeRoleError,
    operation::assume_role_with_web_identity::AssumeRoleWithWebIdentityError,
    types::{Credentials as SdkCredentials, PolicyDescriptorType},
};
use aws_smithy_runtime_api::client::result::ConnectorError;
use tracing::{debug, info, warn};

/// The port's error for a request that failed. Only what STS answered is read
/// for its meaning: the text of a request that got no answer holds words of a
/// TLS library, a proxy or a credential helper ("invalid", "expired", "not
/// found") that say nothing about the code, the keys or the role.
fn map_sdk_error<E, R>(
    error: &SdkError<E, R>,
    resource: &str,
    operation: &str,
    signer: &str,
    proxy: Option<&StsProxy>,
) -> StsError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
    R: std::fmt::Debug + 'static,
{
    match error {
        SdkError::ServiceError(answer) => map_answer(answer.err(), resource, operation),
        _ => unsigned(error, signer).unwrap_or_else(|| {
            StsError::ServiceError(describe_unanswered(error, resource, operation, proxy))
        }),
    }
}

/// What STS answered, by its code and its message.
fn map_answer(error: &impl ProvideErrorMetadata, resource: &str, operation: &str) -> StsError {
    warn!(
        error_code = ?error.code(),
        error_message = ?error.message(),
        "AWS STS service error"
    );
    let text = refusal(error, resource, operation);
    match classify_sts_error(
        error.code().unwrap_or_default(),
        error.message().unwrap_or_default(),
    ) {
        StsErrorKind::MfaRequired => StsError::MfaRequired,
        StsErrorKind::InvalidMfaToken => StsError::InvalidMfaToken,
        StsErrorKind::AccessDenied => StsError::AccessDenied(text),
        StsErrorKind::RoleNotFound => StsError::RoleNotFound(text),
        StsErrorKind::InvalidCredentials => StsError::InvalidCredentials,
        // Of the last three STS never hears: `unsigned` tells them.
        StsErrorKind::ServiceError
        | StsErrorKind::CredentialsMissing
        | StsErrorKind::SsoLoginNeeded(_)
        | StsErrorKind::KeysUnreadable => StsError::ServiceError(text),
    }
}

fn code_and_message(error: &impl ProvideErrorMetadata) -> String {
    format!(
        "{}: {}",
        error.code().unwrap_or("Unknown"),
        error.message().unwrap_or("No error message")
    )
}

fn refusal(error: &impl ProvideErrorMetadata, resource: &str, operation: &str) -> String {
    let answer = code_and_message(error);
    CoreError::aws_sdk(format!("Failed to {operation} '{resource}': {answer}")).to_string()
}

/// Why there were no keys of the profile `signer` to sign the request with,
/// when that is what failed. The SDK reports it as a request it could not
/// dispatch, which reads as the network: no request was sent.
///
/// A provider makes requests of its own, to the STS a source role is assumed
/// at or to IAM Identity Center. What those answered is told as an answer: the
/// keys are there, and AWS refused them. One that could not be reached is the
/// network.
fn unsigned(error: &(dyn std::error::Error + 'static), signer: &str) -> Option<StsError> {
    let chain: Vec<_> = std::iter::successors(Some(error), |error| error.source()).collect();
    // The SDK gave up on a slow provider (a `credential_process` that waits
    // for a person). Its error for that is private, so only the text tells.
    if let Some(timeout) = chain.last().map(ToString::to_string)
        && timeout.starts_with("identity resolver timed out")
    {
        return Some(StsError::CredentialsMissing(unreadable(signer, &timeout)));
    }
    let (at, provider) = chain
        .iter()
        .enumerate()
        .rev()
        .find_map(|(at, cause)| Some((at, cause.downcast_ref::<CredentialsError>()?)))?;
    let below = &chain[at + 1..];
    if below.iter().any(|cause| cause.is::<ConnectorError>()) {
        return None;
    }
    if let Some(answer) = below.iter().find_map(|cause| answer_of(*cause)) {
        let operation = "get the AWS keys of";
        return Some(match map_answer(answer, signer, operation) {
            // The other verdicts are on what kurama sent, and none of it was
            // part of that request. One on an MFA code would have it wait for
            // the next code, and one on the keys does not say whose they are.
            StsError::MfaRequired | StsError::InvalidMfaToken | StsError::InvalidCredentials => {
                StsError::AccessDenied(refusal(answer, signer, operation))
            }
            told => told,
        });
    }
    debug!(error = %causes(error), "no keys to sign the request with");
    let secret = below
        .iter()
        .find_map(|cause| cause.downcast_ref::<SecretError>());
    Some(match secret {
        Some(secret) => StsError::KeysUnreadable(secret.to_string()),
        None => StsError::CredentialsMissing(missing_reason(provider, signer)),
    })
}

/// What a service answered, when `cause` is that. An error the SDK has no
/// type for is its `ErrorMetadata`.
fn answer_of<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a ErrorMetadata> {
    cause
        .downcast_ref::<AssumeRoleError>()
        .map(ProvideErrorMetadata::meta)
        .or_else(|| {
            cause
                .downcast_ref::<AssumeRoleWithWebIdentityError>()
                .map(ProvideErrorMetadata::meta)
        })
        .or_else(|| cause.downcast_ref::<ErrorMetadata>())
}

/// What a person can act on. When no provider had anything, that is what the
/// SDK found wrong with the profile: the other providers it lists were never
/// set up.
fn missing_reason(error: &CredentialsError, signer: &str) -> String {
    use std::error::Error;
    let cause = error.source().map(causes);
    let reason = match error {
        CredentialsError::CredentialsNotLoaded(_) => cause.as_deref().and_then(|attempts| {
            attempts.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("Profile: the credential provider was not enabled: ")
            })
        }),
        _ => cause.as_deref(),
    };
    match (reason, error) {
        (Some(reason), _) => unreadable(signer, reason),
        (None, CredentialsError::CredentialsNotLoaded(_)) => none_found(signer),
        (None, error) => unreadable(signer, &error.to_string()),
    }
}

fn unreadable(signer: &str, reason: &str) -> String {
    format!("the AWS keys of profile {signer} could not be read: {reason}")
}

fn none_found(signer: &str) -> String {
    format!("no AWS credentials were found for profile {signer}")
}

/// A request STS did not answer. One that could not be sent through
/// `[aws] sts_proxy` names it: the proxy is the first thing to check.
fn describe_unanswered<E, R>(
    error: &SdkError<E, R>,
    resource: &str,
    operation: &str,
    proxy: Option<&StsProxy>,
) -> String
where
    E: std::error::Error + 'static,
    R: std::fmt::Debug,
{
    let text = match error {
        SdkError::TimeoutError(_) => {
            warn!("{} request timed out", operation);
            format!("Request timeout while {operation} '{resource}'")
        }
        SdkError::DispatchFailure(dispatch_err) => {
            warn!(error = ?dispatch_err, "Network/dispatch failure");
            let cause = causes(error);
            match proxy {
                Some(proxy) => format!(
                    "Network error while {operation} '{resource}' through [aws] sts_proxy {}: {cause}; check that the proxy is running and can reach STS",
                    proxy.url(),
                ),
                None => format!("Network error while {operation} '{resource}': {cause}"),
            }
        }
        _ => format!("Failed to {operation} '{resource}': {}", causes(error)),
    };
    CoreError::aws_sdk(text).to_string()
}

/// Simple AWS STS service wrapper
pub struct StsService {
    client: StsClient,
    /// The provider the client signs with, kept to hand its keys out: the
    /// STS client's own configuration does not give it back.
    keys: Option<SharedCredentialsProvider>,
    /// The profile those keys are of, for the message that they are missing.
    signer: String,
    /// `[aws] sts_proxy`, which every request of `client` goes through.
    proxy: Option<StsProxy>,
}

impl StsService {
    /// An STS client that signs for `profile` with the keys
    /// `OnePasswordConfig::signer` names.
    ///
    /// The region is the one kurama read for the selected profile, whichever
    /// profile is the SDK's: the SDK drops a section whose name holds a
    /// space. Without one the SDK looks in the profile it was handed and in
    /// its `source_profile`.
    pub async fn from_config(kurama_config: &Config, profile: &Profile) -> Self {
        let onepassword = &kurama_config.onepassword;
        let (signer, item) = match onepassword.signer(profile) {
            Signer::Item(item) => (profile.name(), Some(item)),
            Signer::Sdk(handed) => (handed, None),
        };
        let mut builder = AwsConfigBuilder::new()
            .with_profile(signer)
            .with_region(profile.region_raw());
        if let Some(item) = item {
            builder = builder.with_onepassword(OnePasswordCredentialsProvider::new(
                onepassword.clone(),
                item.to_owned(),
            ));
        }
        let config = builder.build().await;
        debug!(
            region = ?config.region().map(|r| r.as_ref()),
            endpoint_url = ?config.endpoint_url(),
            profile = %signer,
            onepassword = item.is_some(),
            "STS client configured"
        );
        Self::from_sdk_config(&config, signer, kurama_config.aws.sts_proxy.clone())
    }

    /// The STS client of `config`, sending every request through `proxy`
    /// when there is one; without one the client is the SDK's own.
    pub(super) fn from_sdk_config(
        config: &aws_config::SdkConfig,
        signer: &str,
        proxy: Option<StsProxy>,
    ) -> Self {
        let mut sts = aws_sdk_sts::config::Builder::from(config);
        if let Some(proxy) = &proxy {
            sts = sts.http_client(super::proxy::build_http_client(proxy));
        }
        let keys = config
            .credentials_provider()
            .map(|keys| SharedCredentialsProvider::new(ReadOnce::new(keys)));
        sts.set_credentials_provider(keys.clone());
        Self {
            client: StsClient::from_conf(sts.build()),
            keys,
            signer: signer.to_owned(),
            proxy,
        }
    }

    /// `error`, or the login to IAM Identity Center that is missing where only
    /// one gives the keys. The files `kurama status` reads say which; the
    /// SDK's error does not.
    async fn find_sso_login(&self, error: StsError) -> StsError {
        if let StsError::CredentialsMissing(refusal) = &error
            && let Ok(find_keys) = read_sdk_files().await
            && let SigningKeys::Sso { profile, login } = find_keys(&self.signer)
        {
            let why = match login {
                SsoLogin::Valid { .. } => refusal.clone(),
                _ => login.describe_lack(&profile),
            };
            return StsError::SsoLoginNeeded { profile, why };
        }
        error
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
            map_sdk_error(
                &e,
                role_arn,
                "assume role",
                &self.signer,
                self.proxy.as_ref(),
            )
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
        let request = self
            .client
            .get_session_token()
            .serial_number(request.mfa_serial)
            .token_code(request.mfa_token)
            .duration_seconds(request.duration_seconds as i32);
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                let error = map_sdk_error(
                    &error,
                    "MFA session",
                    "get session token",
                    &self.signer,
                    self.proxy.as_ref(),
                );
                return Err(self.find_sso_login(error).await);
            }
        };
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
                signer: self.signer.clone(),
                proxy: self.proxy.clone(),
            }
        });
        let (serial, token) = if session_service.is_some() {
            (None, None)
        } else {
            (request.mfa_serial, request.mfa_token)
        };
        let assumed = session_service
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
            .await;
        match assumed {
            Ok(credentials) => Ok(convert_credentials(&credentials)),
            Err(error) => Err(self.find_sso_login(error).await),
        }
    }

    async fn read_signing_keys(&self) -> Result<crate::domain::Credentials, StsError> {
        use aws_credential_types::provider::ProvideCredentials;
        let provider = self
            .keys
            .as_ref()
            .ok_or_else(|| StsError::CredentialsMissing(none_found(&self.signer)))?;
        let keys = match provider.provide_credentials().await {
            Ok(keys) => keys,
            Err(error) => {
                let error = unsigned(&error, &self.signer).unwrap_or_else(|| {
                    StsError::ServiceError(format!(
                        "the profile's AWS credentials could not be read: {}",
                        causes(&error)
                    ))
                });
                return Err(self.find_sso_login(error).await);
            }
        };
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

#[cfg(test)]
#[path = "error_tests.rs"]
mod error_tests;

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
