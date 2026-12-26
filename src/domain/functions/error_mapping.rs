//! Error mapping pure functions
//!
//! This module contains pure functions for error classification and mapping.
//! All functions are:
//! - Pure (no side effects)
//! - Deterministic (same input → same output)
//! - Easily testable without mocks

use crate::domain::types::Remedy;

// ============================================================================
// Error Classification Types
// ============================================================================

/// Classified AWS STS error types
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StsErrorKind {
    /// MFA is required but not provided
    MfaRequired,
    /// MFA token is invalid
    InvalidMfaToken,
    /// Access is denied
    AccessDenied,
    /// Role was not found
    RoleNotFound,
    /// IAM Identity Center has not assigned the role to the person who signed in
    RoleNotAssigned,
    /// Credentials are invalid
    InvalidCredentials,
    /// Generic service error
    ServiceError,
    /// The profile has no access keys to sign a request with
    CredentialsMissing,
    /// The settings of the profile or its login give no access keys; what
    /// changes it, if a command does
    KeysLacking { remedy: Option<Remedy> },
    /// 1Password holds the access keys and did not give them
    KeysUnreadable,
}

// ============================================================================
// Pure Functions
// ============================================================================

/// What a refusal by STS means, by its error code. `AccessDenied` alone is
/// also the answer to an MFA code, which its message tells: AWS starts it with
/// what failed. Any other message quotes names (a user, a role, a policy) that
/// can hold every word.
///
/// # Example
/// ```
/// use kurama::domain::functions::error_mapping::{classify_sts_error, StsErrorKind};
///
/// let denied = "User: arn:aws:iam::123456789012:user/me is not authorized";
/// assert_eq!(classify_sts_error("AccessDenied", denied), StsErrorKind::AccessDenied);
/// assert_eq!(classify_sts_error("NoSuchEntity", ""), StsErrorKind::RoleNotFound);
/// ```
pub fn classify_sts_error(code: &str, message: &str) -> StsErrorKind {
    // The SDK's own errors spell the codes of STS with the suffix.
    match code.strip_suffix("Exception").unwrap_or(code) {
        "AccessDenied" => classify_denial(message),
        // IAM Identity Center; AssumeRoleWithWebIdentity, of the token and of
        // what it claims
        "Forbidden" | "Unauthorized" | "InvalidIdentityToken" | "IDPRejectedClaim" => {
            StsErrorKind::AccessDenied
        }
        // The second is IAM Identity Center's
        "NoSuchEntity" | "ResourceNotFound" => StsErrorKind::RoleNotFound,
        "InvalidClientTokenId" | "SignatureDoesNotMatch" | "ExpiredToken" => {
            StsErrorKind::InvalidCredentials
        }
        _ => StsErrorKind::ServiceError,
    }
}

fn classify_denial(message: &str) -> StsErrorKind {
    let is_about_mfa = ["MultiFactorAuthentication ", "MFA "]
        .iter()
        .any(|start| message.starts_with(start));
    if is_about_mfa && message.contains("required") {
        StsErrorKind::MfaRequired
    } else if is_about_mfa && message.contains("invalid") {
        StsErrorKind::InvalidMfaToken
    } else {
        StsErrorKind::AccessDenied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_told_by_its_code() {
        for (code, expected) in [
            ("AccessDenied", StsErrorKind::AccessDenied),
            ("ForbiddenException", StsErrorKind::AccessDenied),
            ("UnauthorizedException", StsErrorKind::AccessDenied),
            ("InvalidIdentityToken", StsErrorKind::AccessDenied),
            ("IDPRejectedClaim", StsErrorKind::AccessDenied),
            ("NoSuchEntity", StsErrorKind::RoleNotFound),
            ("ResourceNotFoundException", StsErrorKind::RoleNotFound),
            ("TooManyRequestsException", StsErrorKind::ServiceError),
            ("InvalidClientTokenId", StsErrorKind::InvalidCredentials),
            ("SignatureDoesNotMatch", StsErrorKind::InvalidCredentials),
            ("ExpiredToken", StsErrorKind::InvalidCredentials),
            ("ExpiredTokenException", StsErrorKind::InvalidCredentials),
            ("Throttling", StsErrorKind::ServiceError),
        ] {
            // Every word a message could have been read for, in a name.
            let message = "arn:aws:iam::123456789012:role/mfa-required-invalid-expired: not found";
            assert_eq!(classify_sts_error(code, message), expected, "{code}");
        }
    }

    #[test]
    fn a_denial_is_about_the_code_when_its_sentence_starts_so() {
        for (message, expected) in [
            (
                "MultiFactorAuthentication failed with invalid MFA one time pass code. ",
                StsErrorKind::InvalidMfaToken,
            ),
            (
                "MFA authentication is required to assume this role",
                StsErrorKind::MfaRequired,
            ),
            (
                "User: arn:aws:iam::123456789012:user/MFA is required to be invalid",
                StsErrorKind::AccessDenied,
            ),
            (
                "MultiFactorAuthentication failed, unable to validate MFA code. Please verify your MFA serial number is valid and associated with this user.",
                StsErrorKind::AccessDenied,
            ),
        ] {
            assert_eq!(classify_sts_error("AccessDenied", message), expected);
        }
    }
}
