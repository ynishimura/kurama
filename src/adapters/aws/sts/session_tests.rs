use super::*;
use crate::adapters::aws::test_client::mock_http_client;
use crate::ports::sts::{GetSessionTokenRequest, SourceCredentials};
use aws_credential_types::Credentials;
use aws_credential_types::provider::{ProvideCredentials, SharedCredentialsProvider, future};
use aws_smithy_types::body::SdkBody;
use std::sync::mpsc::{self, Receiver};

fn signing(profile: &str, keys: SigningKeys) -> Signing {
    Signing {
        profile: profile.into(),
        keys,
    }
}

fn service(
    operation: &str,
    error: Option<(&str, &str)>,
) -> (StsService, Receiver<http::Request<SdkBody>>) {
    let (status, body) = if let Some((code, message)) = error {
        (
            403,
            format!(
                "<ErrorResponse><Error><Type>Sender</Type><Code>{code}</Code><Message>{message}</Message></Error><RequestId>test</RequestId></ErrorResponse>"
            ),
        )
    } else {
        (
            200,
            format!(
                "<{operation}Response xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"><{operation}Result><Credentials><AccessKeyId>ASIARESULT</AccessKeyId><SecretAccessKey>result-secret</SecretAccessKey><SessionToken>result-token</SessionToken><Expiration>2030-01-01T12:00:00Z</Expiration></Credentials></{operation}Result><ResponseMetadata><RequestId>test</RequestId></ResponseMetadata></{operation}Response>"
            ),
        )
    };
    let (sender, receiver) = mpsc::channel();
    let client = mock_http_client(move |request| {
        let _ = sender.send(request);
        http::Response::builder()
            .status(status)
            .body(body.clone())
            .unwrap()
    });
    let keys = Credentials::new("AKIADEFAULT", "default-secret", None, None, "test");
    let config = aws_sdk_sts::Config::builder()
        .behavior_version_latest()
        .region(aws_sdk_sts::config::Region::new("us-east-1"))
        .credentials_provider(keys.clone())
        .http_client(client)
        .retry_config(aws_sdk_sts::config::retry::RetryConfig::disabled())
        .build();
    (
        StsService {
            client: StsClient::from_conf(config),
            keys: Some(aws_credential_types::provider::SharedCredentialsProvider::new(keys)),
            signing: signing("default", SigningKeys::Sdk),
            proxy: None,
        },
        receiver,
    )
}

#[tokio::test]
async fn session_signer_omits_mfa_and_preserves_role_options() {
    let (service, captured) = service("AssumeRole", None);
    let mut request =
        AssumeRoleRequest::new("arn:aws:iam::123456789012:role/TestRole", "custom-session")
            .with_duration(7200)
            .with_mfa("arn:aws:iam::123456789012:mfa/user", "123456")
            .with_policy_arns(vec!["arn:aws:iam::aws:policy/ReadOnlyAccess".into()]);
    request.source_credentials = Some(SourceCredentials {
        access_key_id: "ASIASIGNER".into(),
        secret_access_key: "signer-secret".into(),
        session_token: "signer-token".into(),
    });
    let response = StsOperations::assume_role(&service, request).await.unwrap();
    assert_eq!(response.access_key_id, "ASIARESULT");
    let request = captured.try_recv().unwrap();
    assert!(
        request
            .headers()
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Credential=ASIASIGNER/")
    );
    assert_eq!(
        request
            .headers()
            .get("x-amz-security-token")
            .map(|v| v.to_str().unwrap()),
        Some("signer-token")
    );
    let body = std::str::from_utf8(request.body().bytes().unwrap()).unwrap();
    assert!(!body.contains("TokenCode") && !body.contains("SerialNumber"));
    assert!(
        body.contains("DurationSeconds=7200") && body.contains("RoleSessionName=custom-session")
    );
    assert!(body.contains("ReadOnlyAccess"));
}

#[tokio::test]
async fn get_session_token_uses_default_signer_and_requested_duration() {
    let (service, captured) = service("GetSessionToken", None);
    let response = service
        .get_session_token(GetSessionTokenRequest {
            mfa_serial: "arn:aws:iam::123456789012:mfa/user".into(),
            mfa_token: "123456".into(),
            duration_seconds: 129600,
        })
        .await
        .unwrap();
    assert_eq!(response.access_key_id, "ASIARESULT");
    assert_eq!(response.secret_access_key, "result-secret");
    assert_eq!(response.session_token, "result-token");
    assert_eq!(
        response.expiration.unwrap().to_rfc3339(),
        "2030-01-01T12:00:00+00:00"
    );
    let request = captured.try_recv().unwrap();
    assert!(
        request
            .headers()
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Credential=AKIADEFAULT/")
    );
    assert!(request.headers().get("x-amz-security-token").is_none());
    let body = std::str::from_utf8(request.body().bytes().unwrap()).unwrap();
    assert!(body.contains("Action=GetSessionToken") && body.contains("TokenCode=123456"));
    assert!(body.contains("SerialNumber=") && body.contains("DurationSeconds=129600"));
}

#[rstest::rstest]
#[case("AssumeRole")]
#[case("GetSessionToken")]
#[tokio::test]
async fn consumed_totp_is_classified_from_aws_error_message(#[case] operation: &str) {
    let (service, _) = service(
        operation,
        Some((
            "AccessDenied",
            "MultiFactorAuthentication failed with invalid MFA one time pass code",
        )),
    );
    let result = if operation == "AssumeRole" {
        StsOperations::assume_role(
            &service,
            AssumeRoleRequest::new("arn:aws:iam::123456789012:role/TestRole", "test")
                .with_mfa("serial", "123456"),
        )
        .await
    } else {
        service
            .get_session_token(GetSessionTokenRequest {
                mfa_serial: "serial".into(),
                mfa_token: "123456".into(),
                duration_seconds: 43200,
            })
            .await
    };
    assert!(
        matches!(result, Err(StsError::InvalidMfaToken)),
        "{result:?}"
    );
}

/// The signing keys are what the provider holds, read without a request.
#[tokio::test]
async fn signing_keys_are_the_providers_and_no_request_is_sent() {
    let (service, captured) = service("GetSessionToken", None);
    let keys = service.read_signing_keys().await.unwrap();
    assert_eq!(keys.access_key_id(), "AKIADEFAULT");
    assert_eq!(keys.secret_access_key(), "default-secret");
    assert_eq!(keys.session_token(), None);
    assert_eq!(keys.expiration(), None);
    assert!(captured.try_recv().is_err());
}

/// No request leaves with a login that has ended, or with settings that lead
/// to no keys. A cached MFA session signs in their place.
#[tokio::test]
async fn nothing_is_sent_for_keys_that_are_known_to_be_lacking() {
    let ended = SigningKeys::Sso {
        profile: "corp".into(),
        login: crate::domain::types::SsoLogin::Expired { renewable: false },
    };
    for keys in [ended, SigningKeys::Unusable("no sso_region".into())] {
        let (mut service, captured) = service("AssumeRole", None);
        service.signing.keys = keys;
        let mut role = AssumeRoleRequest::new("arn:aws:iam::123456789012:role/R", "s");
        let session = GetSessionTokenRequest {
            mfa_serial: "serial".into(),
            mfa_token: "123456".into(),
            duration_seconds: 43200,
        };
        for refused in [
            service.read_signing_keys().await.err(),
            service.get_session_token(session).await.err(),
            service.assume_role(role.clone()).await.err(),
        ] {
            assert!(
                matches!(refused, Some(StsError::KeysLacking(_))),
                "{refused:?}"
            );
        }
        assert!(captured.try_recv().is_err());
        role.source_credentials = Some(SourceCredentials {
            access_key_id: "ASIACACHED".into(),
            secret_access_key: "s".into(),
            session_token: "t".into(),
        });
        service.assume_role(role).await.unwrap();
        assert!(captured.try_recv().is_ok());
    }
}

fn service_with(keys: Option<SharedCredentialsProvider>) -> StsService {
    StsService {
        client: StsClient::from_conf(
            aws_sdk_sts::Config::builder()
                .behavior_version_latest()
                .region(aws_sdk_sts::config::Region::new("us-east-1"))
                .build(),
        ),
        keys,
        signing: signing("dev", SigningKeys::Missing("dev".into())),
        proxy: None,
    }
}

/// A client with no credentials provider has no keys to hand out: they are
/// missing, not something STS rejected.
#[tokio::test]
async fn no_provider_is_missing_credentials_not_a_rejection() {
    let result = service_with(None).read_signing_keys().await;
    assert!(
        matches!(result, Err(StsError::CredentialsMissing(_))),
        "{result:?}"
    );
}

/// Why the keys could not be had decides what a person does next: a store
/// that is locked, or a provider that broke. Neither text is the SDK's
/// `Debug` form.
#[tokio::test]
async fn a_provider_that_failed_says_why() {
    #[derive(Debug)]
    struct Failing(fn() -> CredentialsError);
    impl ProvideCredentials for Failing {
        fn provide_credentials<'a>(&'a self) -> future::ProvideCredentials<'a>
        where
            Self: 'a,
        {
            future::ProvideCredentials::ready(Err((self.0)()))
        }
    }
    let read = async |error: fn() -> CredentialsError| {
        service_with(Some(SharedCredentialsProvider::new(Failing(error))))
            .read_signing_keys()
            .await
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        read(|| CredentialsError::provider_error(SecretError::needs_a_person("locked"))).await,
        "this profile's AWS keys could not be read: locked"
    );
    let broken = read(|| CredentialsError::provider_error("disk on fire")).await;
    assert!(broken.ends_with(": disk on fire"), "{broken}");
    assert!(!broken.contains("ProviderError("), "{broken}");
}
