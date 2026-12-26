//! AWS STS service wrapper
//!
//! This module provides a simple wrapper around the AWS STS client.
//! Implements the `StsOperations` port for dependency injection.

use super::signing_keys::ReadOnce;
use crate::adapters::auth::OnePasswordCredentialsProvider;
use crate::adapters::aws::config_builder::AwsConfigBuilder;
use crate::adapters::aws::sdk_files::{read_signing_keys, read_source_key};
use crate::adapters::config::Config;
use crate::adapters::config::aws::StsProxy;
use crate::adapters::error::CoreError;
use crate::adapters::utils::error_chain::causes;
use crate::domain::functions::error_mapping::{StsErrorKind, classify_sts_error};
use crate::domain::types::{KeysLack, Profile, SigningKeys};
use crate::ports::secret::SecretError;
use crate::ports::sts::{AssumeRoleRequest, StsCredentials, StsError, StsOperations};
use async_trait::async_trait;
use aws_credential_types::provider::SharedCredentialsProvider;
use aws_credential_types::provider::error::CredentialsError;
use aws_sdk_sso::operation::get_role_credentials::GetRoleCredentialsError;
use aws_sdk_sts::{
    Client as StsClient,
    error::{ErrorMetadata, ProvideErrorMetadata, SdkError},
    operation::assume_role::AssumeRoleError,
    operation::assume_role_with_web_identity::AssumeRoleWithWebIdentityError,
    types::{Credentials as SdkCredentials, PolicyDescriptorType},
};
use aws_smithy_runtime_api::client::result::ConnectorError;
use tracing::{debug, info, warn};

/// Whose keys sign the requests of a client, and where they are.
#[derive(Clone)]
pub(super) struct Signing {
    /// The profile, for the messages.
    pub profile: String,
    pub keys: SigningKeys,
}

/// The port's error for a request that failed. Only what STS answered is read
/// for its meaning: the text of a request that got no answer holds words of a
/// TLS library, a proxy or a credential helper ("invalid", "expired", "not
/// found") that say nothing about the code, the keys or the role.
fn map_sdk_error<E, R>(
    error: &SdkError<E, R>,
    resource: &str,
    operation: &str,
    signing: &Signing,
    proxy: Option<&StsProxy>,
) -> StsError
where
    E: ProvideErrorMetadata + std::error::Error + 'static,
    R: std::fmt::Debug + 'static,
{
    match error {
        SdkError::ServiceError(answer) => map_answer(answer.err(), resource, operation),
        _ => unsigned(error, signing).unwrap_or_else(|| {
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
        // Of the last four STS never hears: `unsigned` tells them.
        StsErrorKind::ServiceError
        | StsErrorKind::RoleNotAssigned
        | StsErrorKind::CredentialsMissing
        | StsErrorKind::KeysLacking { .. }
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

/// Why there were no keys of the profile to sign the request with, when that is what failed. The SDK reports it as a request it could not
/// dispatch, which reads as the network: no request was sent.
///
/// A provider makes requests of its own, to the STS a source role is assumed
/// at or to IAM Identity Center. What those answered is told as an answer: the
/// keys are there, and AWS refused them. One that could not be reached is the
/// network.
///
/// `Runtime::get_keys` has seen a valid login of an SSO profile. A failure that is
/// not about it is no reason to sign in again, nor to store keys.
fn unsigned(error: &(dyn std::error::Error + 'static), signing: &Signing) -> Option<StsError> {
    let signer = signing.profile.as_str();
    let missing = |text| match signing.keys {
        SigningKeys::Sso { .. } => StsError::ServiceError(text),
        _ => StsError::CredentialsMissing(text),
    };
    let chain: Vec<_> = std::iter::successors(Some(error), |error| error.source()).collect();
    // The SDK gave up on a slow provider (a `credential_process` that waits
    // for a person). Its error for that is private, so only the text tells.
    if let Some(timeout) = chain.last().map(ToString::to_string)
        && timeout.starts_with("identity resolver timed out")
    {
        return Some(missing(unreadable(signer, &timeout)));
    }
    let (at, provider) = chain
        .iter()
        .enumerate()
        .rev()
        .find_map(|(at, cause)| Some((at, cause.downcast_ref::<CredentialsError>()?)))?;
    let below = &chain[at + 1..];
    // The SDK looked where the AWS files say the keys are, and is not there.
    if let (SigningKeys::Sdk, CredentialsError::CredentialsNotLoaded(_)) = (&signing.keys, provider)
    {
        return Some(StsError::KeysLacking(KeysLack {
            reason: format!(
                "profile {signer} signs with the role of an instance or a container (credential_source), and none answered"
            ),
            remedy: None,
        }));
    }
    if below.iter().any(|cause| cause.is::<ConnectorError>()) {
        return None;
    }
    if let Some(answer) = below.iter().find_map(|cause| answer_of(*cause)) {
        if let SigningKeys::Sso {
            profile,
            account_id,
            role_name,
            ..
        } = &signing.keys
            && let Some(refused) = below
                .iter()
                .find_map(|cause| cause.downcast_ref::<GetRoleCredentialsError>())
        {
            let said = code_and_message(answer);
            if refused.is_unauthorized_exception() {
                // By its file the login is valid, which `kurama login` would keep.
                let reason = unreadable(signer, &said);
                let lack = KeysLack::of_login(profile, Some("--force"), reason);
                return Some(StsError::KeysLacking(lack));
            }
            if refused.code() == Some("ForbiddenException") {
                return Some(StsError::RoleNotAssigned(format!(
                    "the person who is signed in does not have the permission set {role_name} of account {account_id}, which profile {profile} names ({said})"
                )));
            }
        }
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
        None => missing(missing_reason(provider, signer)),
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
        .or_else(|| {
            cause
                .downcast_ref::<GetRoleCredentialsError>()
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
    signing: Signing,
    /// `[aws] sts_proxy`, which every request of `client` goes through.
    proxy: Option<StsProxy>,
}

impl StsService {
    /// An STS client that signs for `profile` with the keys
    /// `read_signing_keys` finds.
    ///
    /// The region is the one kurama read for the selected profile, whichever
    /// profile is the SDK's: the SDK drops a section whose name holds a
    /// space. Without one the SDK looks in the profile it was handed and in
    /// its `source_profile`.
    pub async fn from_config(kurama_config: &Config, profile: &Profile) -> Self {
        let onepassword = &kurama_config.onepassword;
        let keys = read_signing_keys(onepassword).await(profile);
        let (signer, item) = match keys {
            SigningKeys::OnePassword => (profile.name(), onepassword.keys_item(profile)),
            _ => (onepassword.source_of(profile), None),
        };
        let mut builder = AwsConfigBuilder::new()
            .with_profile(signer)
            .with_region(profile.region_raw());
        if let Some(item) = item {
            builder = builder.with_keys(OnePasswordCredentialsProvider::new(
                onepassword.clone(),
                item.to_owned(),
            ));
        } else if let Some(key) = read_source_key(profile).await {
            builder = builder.with_keys(key);
        }
        let config = builder.build().await;
        debug!(
            region = ?config.region().map(|r| r.as_ref()),
            endpoint_url = ?config.endpoint_url(),
            profile = %signer,
            onepassword = item.is_some(),
            "STS client configured"
        );
        let signing = Signing {
            profile: signer.to_owned(),
            keys,
        };
        Self::from_sdk_config(&config, signing, kurama_config.aws.sts_proxy.clone())
    }

    /// Where the keys are that sign its requests.
    pub fn signing_keys(&self) -> &SigningKeys {
        &self.signing.keys
    }

    /// The STS client of `config`, sending every request through `proxy`
    /// when there is one; without one the client is the SDK's own.
    pub(super) fn from_sdk_config(
        config: &aws_config::SdkConfig,
        signing: Signing,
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
            signing,
            proxy,
        }
    }

    /// Send one AssumeRole, signed by the keys of this service
    async fn send_assume_role(
        &self,
        request: AssumeRoleRequest,
    ) -> Result<SdkCredentials, StsError> {
        let AssumeRoleRequest {
            role_arn,
            session_name,
            duration_seconds: duration,
            mfa_serial,
            mfa_token,
            policy_arns,
            external_id,
            source_credentials: _,
        } = request;
        info!(
            role_arn = %role_arn,
            session_name = %session_name,
            duration_seconds = ?duration,
            mfa_required = mfa_serial.is_some(),
            external_id = ?external_id,
            policy_arns_count = policy_arns.as_ref().map(|v| v.len()).unwrap_or(0),
            "Starting AssumeRole request"
        );

        let mut request = self
            .client
            .assume_role()
            .role_arn(&role_arn)
            .role_session_name(&session_name)
            .set_external_id(external_id);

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
                &role_arn,
                "assume role",
                &self.signing,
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
                    &self.signing,
                    self.proxy.as_ref(),
                )
            })?;
        response
            .credentials()
            .map(convert_credentials)
            .ok_or_else(|| StsError::ServiceError("No credentials returned from STS".into()))
    }

    async fn assume_role(
        &self,
        mut request: AssumeRoleRequest,
    ) -> Result<StsCredentials, StsError> {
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
                signing: self.signing.clone(),
                proxy: self.proxy.clone(),
            }
        });
        if session_service.is_some() {
            (request.mfa_serial, request.mfa_token) = (None, None);
        }
        session_service
            .as_ref()
            .unwrap_or(self)
            .send_assume_role(request)
            .await
            .map(|credentials| convert_credentials(&credentials))
    }

    async fn read_signing_keys(&self) -> Result<crate::domain::Credentials, StsError> {
        use aws_credential_types::provider::ProvideCredentials;
        let provider = self
            .keys
            .as_ref()
            .ok_or_else(|| StsError::CredentialsMissing(none_found(&self.signing.profile)))?;
        let keys = provider.provide_credentials().await.map_err(|error| {
            unsigned(&error, &self.signing).unwrap_or_else(|| {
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

#[cfg(test)]
#[path = "error_tests.rs"]
mod error_tests;

#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;
