//! Tests of what a failed STS request is reported as.

use super::*;
use aws_sdk_sts::operation::get_session_token::GetSessionTokenError;
use aws_sdk_sts::types::error::ExpiredTokenException;

type Failure = SdkError<GetSessionTokenError, ()>;

fn reported(error: &Failure) -> StsError {
    reported_for(SigningKeys::Sdk, error)
}

fn reported_for(keys: SigningKeys, error: &Failure) -> StsError {
    let signing = Signing {
        profile: "default".into(),
        keys,
    };
    map_sdk_error(error, "MFA session", "get session token", &signing, None)
}

fn answered(code: &str, message: &str) -> StsError {
    let answer =
        GetSessionTokenError::generic(ErrorMetadata::builder().code(code).message(message).build());
    reported(&SdkError::service_error(answer, ()))
}

/// As the SDK reports a provider's failure: a request it could not dispatch.
fn provider_failed(error: CredentialsError) -> Failure {
    SdkError::dispatch_failure(ConnectorError::other(error.into(), None))
}

fn without_keys(error: CredentialsError) -> StsError {
    reported(&provider_failed(error))
}

#[test]
fn an_answer_is_told_by_its_code_and_message() {
    for (code, message, expected) in [
        (
            "AccessDenied",
            "MultiFactorAuthentication failed with invalid MFA one time pass code.",
            "Invalid MFA token",
        ),
        ("AccessDenied", "MFA is required", "MFA required"),
        // The request is one for an MFA session, and what is invalid the key.
        (
            "InvalidClientTokenId",
            "The security token included in the request is invalid.",
            "Invalid credentials",
        ),
        (
            "SignatureDoesNotMatch",
            "Credential mismatch",
            "Invalid credentials",
        ),
        ("ExpiredToken", "Token has expired", "Invalid credentials"),
        (
            "AccessDenied",
            "User is not authorized",
            "Access denied: AWS SDK error: Failed to get session token 'MFA session': AccessDenied: User is not authorized",
        ),
        (
            "NoSuchEntity",
            "Role does not exist",
            "Role not found: AWS SDK error: Failed to get session token 'MFA session': NoSuchEntity: Role does not exist",
        ),
        (
            "Throttling",
            "Rate exceeded",
            "STS service error: AWS SDK error: Failed to get session token 'MFA session': Throttling: Rate exceeded",
        ),
    ] {
        assert_eq!(answered(code, message).to_string(), expected);
    }
}

/// Words that mean something in an answer mean nothing here: a retry with
/// another code, or a cached session thrown away, would follow from them.
#[test]
fn a_request_without_an_answer_is_never_a_verdict() {
    for cause in [
        "invalid peer certificate: UnknownIssuer",
        "invalid peer certificate: certificate expired",
        "proxy authentication required",
        "unsuccessful tunnel: 404 not found",
    ] {
        let error = reported(&SdkError::dispatch_failure(ConnectorError::io(
            cause.into(),
        )));
        assert!(
            matches!(&error, StsError::ServiceError(text)
                if text.contains("Network error") && text.contains(cause)),
            "{error:?}"
        );
    }
}

#[test]
fn keys_that_cannot_be_had_are_reported_with_the_reason() {
    let reported = reported_for(
        SigningKeys::Missing("default".into()),
        &provider_failed(CredentialsError::not_loaded_no_source()),
    );
    assert!(
        matches!(&reported, StsError::CredentialsMissing(text)
            if text == "no AWS credentials were found for profile default"),
        "{reported:?}"
    );
    for (error, expected) in [
        (
            CredentialsError::invalid_configuration("profile missing aws_secret_access_key"),
            "the AWS keys of profile default could not be read: profile missing aws_secret_access_key",
        ),
        // Each layer of the SDK says that loading failed; the last says why.
        (
            CredentialsError::provider_error(CredentialsError::provider_error("token expired")),
            "the AWS keys of profile default could not be read: token expired",
        ),
        (
            CredentialsError::provider_timed_out(std::time::Duration::from_secs(5)),
            "the AWS keys of profile default could not be read: credentials provider timed out after 5 seconds",
        ),
    ] {
        let reported = without_keys(error);
        assert!(
            matches!(reported, StsError::CredentialsMissing(_)),
            "{reported:?}"
        );
        assert_eq!(reported.to_string(), expected);
    }
}

/// No request reaches an instance or a container that is not there, and that is
/// no network to mend.
#[test]
fn a_source_that_is_not_here_is_a_setting_to_change() {
    let refused = ConnectorError::io("connection refused".into());
    for error in [
        CredentialsError::not_loaded("IMDS disabled"),
        CredentialsError::not_loaded(refused),
    ] {
        let reported = without_keys(error);
        let StsError::KeysLacking(lack) = reported else {
            panic!("{reported:?}");
        };
        assert!(
            lack.reason
                .contains("profile default signs with the role of an instance")
        );
        assert_eq!(lack.remedy, None);
    }
}

/// IAM Identity Center, or the STS a source role is assumed at, did not
/// answer: storing other keys would not help.
#[test]
fn a_provider_that_cannot_reach_its_endpoint_is_the_network() {
    let nested: Failure =
        SdkError::dispatch_failure(ConnectorError::io("connection refused".into()));
    let error = without_keys(CredentialsError::provider_error(nested));
    assert!(
        matches!(&error, StsError::ServiceError(text) if text.contains("connection refused")),
        "{error:?}"
    );
}

/// The keys of a source role are there and AWS refused them, or was busy:
/// `aws configure` would change nothing.
#[test]
fn an_answer_to_the_provider_is_an_answer() {
    let answer =
        |code: &str, message: &str| ErrorMetadata::builder().code(code).message(message).build();
    let sts = |code: &str, message: &str| {
        let refused = AssumeRoleError::generic(answer(code, message));
        CredentialsError::provider_error(refused)
    };
    let expired = ExpiredTokenException::builder()
        .meta(answer("ExpiredTokenException", "Token expired"))
        .build();
    for (error, expected) in [
        // The errors the SDK has a type for hold no `ErrorMetadata` below.
        (
            CredentialsError::provider_error(AssumeRoleError::ExpiredTokenException(
                expired.clone(),
            )),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': ExpiredTokenException: Token expired",
        ),
        (
            CredentialsError::provider_error(
                AssumeRoleWithWebIdentityError::ExpiredTokenException(expired),
            ),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': ExpiredTokenException: Token expired",
        ),
        // Nothing here is about the code kurama sent: another one would be
        // waited for and refused the same way.
        (
            sts(
                "AccessDenied",
                "MultiFactorAuthentication failed with invalid MFA one time pass code.",
            ),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': AccessDenied: MultiFactorAuthentication failed with invalid MFA one time pass code.",
        ),
        (
            sts(
                "ValidationError",
                "arn:aws:iam::12345:role/mfa-admin is invalid",
            ),
            "STS service error: AWS SDK error: Failed to get the AWS keys of 'default': ValidationError: arn:aws:iam::12345:role/mfa-admin is invalid",
        ),
        (
            sts("AccessDenied", "User is not authorized"),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': AccessDenied: User is not authorized",
        ),
        (
            sts(
                "InvalidClientTokenId",
                "The security token included in the request is invalid.",
            ),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': InvalidClientTokenId: The security token included in the request is invalid.",
        ),
        (
            sts("InvalidIdentityToken", "Incorrect token audience"),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': InvalidIdentityToken: Incorrect token audience",
        ),
        (
            sts("IDPRejectedClaim", "claim rejected"),
            "Access denied: AWS SDK error: Failed to get the AWS keys of 'default': IDPRejectedClaim: claim rejected",
        ),
        (
            sts("Throttling", "Rate exceeded"),
            "STS service error: AWS SDK error: Failed to get the AWS keys of 'default': Throttling: Rate exceeded",
        ),
    ] {
        assert_eq!(without_keys(error).to_string(), expected);
    }
}

/// The SDK stops waiting for the keys: a `credential_process` that waits for a
/// person, mostly. A source role's STS that stalls reads the same, and the
/// message says that it is the keys that took too long.
#[test]
fn keys_that_take_too_long_are_not_the_network() {
    let error = reported(&SdkError::dispatch_failure(ConnectorError::other(
        "identity resolver timed out after 5s".into(),
        None,
    )));
    assert!(
        matches!(error, StsError::CredentialsMissing(_)),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "the AWS keys of profile default could not be read: identity resolver timed out after 5s"
    );
}

/// A new login helps when IAM Identity Center did not take this one, and with
/// nothing else: `Runtime::get_keys` found it valid.
#[test]
fn only_a_refused_login_asks_for_a_new_one() {
    use aws_sdk_sso::types::error::{TooManyRequestsException, UnauthorizedException};
    let sso = |error: CredentialsError| {
        let keys = SigningKeys::Sso {
            profile: "corp".into(),
            account_id: "111122223333".into(),
            role_name: "Admin".into(),
            portal: Default::default(),
            login: crate::domain::types::SsoLogin::Expired { renewable: true },
        };
        reported_for(keys, &provider_failed(error))
    };
    let answer =
        |code: &str, message: &str| ErrorMetadata::builder().code(code).message(message).build();
    let answered = |error: GetRoleCredentialsError| sso(CredentialsError::provider_error(error));

    let refused = answered(GetRoleCredentialsError::UnauthorizedException(
        UnauthorizedException::builder()
            .meta(answer("UnauthorizedException", "Session token not found"))
            .build(),
    ));
    let StsError::KeysLacking(lack) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(
        lack.remedy.map(|remedy| remedy.command()).as_deref(),
        Some("kurama login corp --force")
    );
    assert_eq!(
        lack.reason,
        "the AWS keys of profile default could not be read: UnauthorizedException: Session token not found"
    );

    let busy = GetRoleCredentialsError::TooManyRequestsException(
        TooManyRequestsException::builder()
            .meta(answer("TooManyRequestsException", "slow down"))
            .build(),
    );
    let forbidden = GetRoleCredentialsError::generic(answer("ForbiddenException", "No access"));
    let absent = GetRoleCredentialsError::generic(answer("ResourceNotFoundException", "No role"));
    let late = CredentialsError::provider_timed_out(std::time::Duration::from_secs(5));
    assert!(matches!(answered(busy), StsError::ServiceError(_)));
    let not_assigned = answered(forbidden);
    assert!(
        matches!(not_assigned, StsError::RoleNotAssigned(_)),
        "{not_assigned:?}"
    );
    assert_eq!(
        not_assigned.to_string(),
        "the person who is signed in does not have the permission set Admin of account 111122223333, which profile corp names (ForbiddenException: No access)"
    );
    assert!(matches!(answered(absent), StsError::RoleNotFound(_)));
    assert!(matches!(sso(late), StsError::ServiceError(_)));
}
