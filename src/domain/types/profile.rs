//! Profile value object
//!
//! This module defines the AWS profile configuration as a type-safe value object.
//!
//! ## Design Notes
//!
//! The Profile struct keeps raw String fields for serialization
//! compatibility with AWS config files.

use crate::domain::functions::validation::extract_account_id;
use serde::{Deserialize, Serialize};

/// How a profile turns into credentials: by assuming its `role_arn`, with the
/// role IAM Identity Center gives for its login, or -- with neither -- as the
/// IAM user its long-term keys belong to (the keys themselves, or the MFA
/// session they get with `mfa_serial`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAuth {
    Role,
    Sso,
    IamUser,
}

impl ProfileAuth {
    /// The stable name `status --json` reports and errors name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::Sso => "sso",
            Self::IamUser => "iam_user",
        }
    }
}

/// The role an SSO profile names. One of the two alone makes it an SSO profile
/// too: the AWS CLI refuses it then, rather than use other keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SsoRole {
    pub account_id: Option<String>,
    pub role_name: Option<String>,
}

/// `sso account=111122223333 role=Admin`
impl std::fmt::Display for SsoRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let or_none = |value: &Option<String>| value.clone().unwrap_or_else(|| "-".into());
        let (account, role) = (or_none(&self.account_id), or_none(&self.role_name));
        write!(f, "sso account={account} role={role}")
    }
}

/// AWS profile configuration
///
/// Represents an AWS CLI profile with role assumption configuration.
///
/// # Builder Pattern
///
/// Use the `with_*()` methods for fluent construction:
///
/// ```ignore
/// let profile = Profile::new("prod")
///     .with_role_arn_raw(role_arn)
///     .with_mfa_serial_raw(mfa)
///     .with_region_raw(region);
/// ```
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Profile {
    /// Profile name
    name: String,

    /// IAM Role ARN to assume
    role_arn: Option<String>,

    /// Source profile for credentials
    source_profile: Option<String>,

    /// MFA device serial number
    mfa_serial: Option<String>,

    /// AWS region
    region: Option<String>,

    /// Custom role session name
    role_session_name: Option<String>,

    /// Session duration in seconds
    duration_seconds: Option<u64>,

    /// A name only `~/.aws/credentials` has
    credentials_only: bool,

    /// It says itself where its credentials come from
    /// (`web_identity_token_file`, `credential_source`)
    own_source: bool,

    /// The role `sso_account_id` and `sso_role_name` name
    sso: Option<SsoRole>,

    /// Its own source signs for it, or that of the profile its
    /// `source_profile` leads to
    signed_by_own_source: bool,
}

impl Profile {
    /// Create a new profile with the given name
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// The profile of a name only `~/.aws/credentials` has: an IAM user whose
    /// own keys sign. Besides those its section gives a region, nothing else.
    /// `default` is a profile on every machine, so it is none of these.
    pub fn of_credentials_file(name: &str, region: Option<String>) -> Self {
        Self {
            region,
            credentials_only: name != "default",
            ..Self::new(name)
        }
    }

    // =========================================================================
    // Accessors
    // =========================================================================

    /// Get the profile name
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Get the raw role ARN string
    pub fn role_arn_raw(&self) -> Option<&str> {
        self.role_arn.as_deref()
    }

    /// The profile whose keys assume the role. A profile without a role has
    /// keys of its own, whatever its `source_profile` says.
    pub fn source_profile(&self) -> Option<&str> {
        self.source_profile
            .as_deref()
            .filter(|_| self.can_assume_role())
    }

    /// The MFA device a code is asked for. One belongs to an IAM user, whom a
    /// source of the profile's own is not.
    pub fn mfa_serial_raw(&self) -> Option<&str> {
        self.mfa_serial
            .as_deref()
            .filter(|_| !self.has_own_source())
    }

    /// Get the raw region string
    pub fn region_raw(&self) -> Option<&str> {
        self.region.as_deref()
    }

    /// Get the role session name
    #[cfg(test)]
    pub fn role_session_name(&self) -> Option<&str> {
        self.role_session_name.as_deref()
    }

    /// Get the duration in seconds
    pub fn duration_seconds(&self) -> Option<u64> {
        self.duration_seconds
    }

    // =========================================================================
    // Pure predicate functions
    // =========================================================================

    /// Check if profile requires MFA
    pub fn requires_mfa(&self) -> bool {
        self.mfa_serial_raw().is_some()
    }

    /// Whether kurama assumes the role of the profile. One with its own source
    /// the AWS SDK assumes: it alone gets at the keys or the token.
    pub fn can_assume_role(&self) -> bool {
        self.role_arn.is_some() && !self.has_own_source()
    }

    /// How the profile turns into credentials
    pub fn auth(&self) -> ProfileAuth {
        match (&self.role_arn, &self.sso) {
            (Some(_), _) => ProfileAuth::Role,
            (None, Some(_)) => ProfileAuth::Sso,
            (None, None) => ProfileAuth::IamUser,
        }
    }

    /// The role of an SSO profile.
    pub fn sso(&self) -> Option<&SsoRole> {
        self.sso
            .as_ref()
            .filter(|_| self.auth() == ProfileAuth::Sso)
    }

    /// What of a profile kurama assumes no role for leaves nothing to attach
    /// ReadOnlyAccess to; it follows the profile's name.
    pub fn why_not_read_only(&self) -> &'static str {
        match self.auth() {
            ProfileAuth::Role => {
                "names its own source of credentials, for which the AWS SDK assumes the role and takes no session policy"
            }
            ProfileAuth::Sso => {
                "gets its role from IAM Identity Center, which takes no session policy"
            }
            ProfileAuth::IamUser => {
                "has no role_arn, and an IAM user's long-term keys take no session policy"
            }
        }
    }

    /// Check if the profile says itself where its credentials come from. SSO
    /// settings beside a role and its `source_profile` do not count: the AWS
    /// tools follow the `source_profile`.
    pub fn has_own_source(&self) -> bool {
        let is_sourced_role = self.role_arn.is_some() && self.source_profile.is_some();
        self.own_source || (self.sso.is_some() && !is_sourced_role)
    }

    /// Whether a source only the AWS SDK reaches signs for the profile, and so
    /// no 1Password item
    pub fn is_signed_by_own_source(&self) -> bool {
        self.signed_by_own_source
    }

    /// Whether only the profile's own keys in `~/.aws/credentials` sign for it
    pub fn is_credentials_only(&self) -> bool {
        self.credentials_only
    }

    /// Check if profile has a region configured
    pub fn has_region(&self) -> bool {
        self.region.is_some()
    }

    // =========================================================================
    // Pure extraction functions (delegate to domain functions)
    // =========================================================================

    /// Extract account ID from role ARN
    ///
    /// Returns `None` if no valid role ARN is set or account ID is invalid.
    /// Uses domain validation to ensure account ID is 12 digits.
    pub fn account_id(&self) -> Option<&str> {
        self.role_arn
            .as_ref()
            .and_then(|arn| extract_account_id(arn))
    }

    // =========================================================================
    // Builder pattern (FP style - returns new instance)
    // =========================================================================

    /// Set the role ARN from a raw string (for AWS config parsing)
    #[must_use]
    #[cfg(test)]
    pub fn with_role_arn_raw(mut self, role_arn: impl Into<String>) -> Self {
        self.role_arn = Some(role_arn.into());
        self
    }

    /// Set the MFA serial from a raw string (for AWS config parsing)
    #[must_use]
    #[cfg(test)]
    pub fn with_mfa_serial_raw(mut self, mfa_serial: impl Into<String>) -> Self {
        self.mfa_serial = Some(mfa_serial.into());
        self
    }

    /// Set the region from a raw string (for AWS config parsing)
    #[must_use]
    pub fn with_region_raw(mut self, region: impl Into<String>) -> Self {
        self.region = Some(region.into());
        self
    }

    /// Set the duration in seconds
    #[must_use]
    #[cfg(test)]
    pub fn with_duration_seconds(mut self, duration: u64) -> Self {
        self.duration_seconds = Some(duration);
        self
    }

    // =========================================================================
    // Mutable setters (for config parsing)
    // =========================================================================

    /// Set role ARN (mutable, for config parsing)
    pub fn set_role_arn(&mut self, role_arn: impl Into<String>) {
        self.role_arn = Some(role_arn.into());
    }

    /// Set source profile (mutable, for config parsing)
    pub fn set_source_profile(&mut self, source: impl Into<String>) {
        self.source_profile = Some(source.into());
    }

    /// Set MFA serial (mutable, for config parsing)
    pub fn set_mfa_serial(&mut self, serial: impl Into<String>) {
        self.mfa_serial = Some(serial.into());
    }

    /// Set region (mutable, for config parsing)
    pub fn set_region(&mut self, region: impl Into<String>) {
        self.region = Some(region.into());
    }

    /// Say that the profile names its own source (mutable, for config parsing)
    pub fn set_own_source(&mut self) {
        self.own_source = true;
    }

    /// Set the account of an SSO role (mutable, for config parsing)
    pub fn set_sso_account_id(&mut self, account_id: impl Into<String>) {
        self.sso.get_or_insert_default().account_id = Some(account_id.into());
    }

    /// Set the name of an SSO role (mutable, for config parsing)
    pub fn set_sso_role_name(&mut self, role_name: impl Into<String>) {
        self.sso.get_or_insert_default().role_name = Some(role_name.into());
    }

    /// Say that such a source signs for the profile (mutable, for config
    /// parsing)
    pub fn set_signed_by_own_source(&mut self) {
        self.signed_by_own_source = true;
    }

    /// Set role session name (mutable, for config parsing)
    pub fn set_role_session_name(&mut self, name: impl Into<String>) {
        self.role_session_name = Some(name.into());
    }

    /// Set duration seconds (mutable, for config parsing)
    pub fn set_duration_seconds(&mut self, duration: u64) {
        self.duration_seconds = Some(duration);
    }

    // =========================================================================
    // Applicative-style validation
    // =========================================================================
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_profile() {
        let profile = Profile::new("test");
        assert_eq!(profile.name(), "test");
        assert!(profile.role_arn_raw().is_none());
        assert!(profile.source_profile().is_none());
        assert!(profile.mfa_serial_raw().is_none());
        assert!(profile.region_raw().is_none());
    }

    #[test]
    fn test_requires_mfa() {
        let profile = Profile::new("test");
        assert!(!profile.requires_mfa());

        let profile = profile.with_mfa_serial_raw("arn:aws:iam::123456789012:mfa/user");
        assert!(profile.requires_mfa());
    }

    #[test]
    fn test_can_assume_role() {
        let profile = Profile::new("test");
        assert!(!profile.can_assume_role());

        let profile = profile.with_role_arn_raw("arn:aws:iam::123456789012:role/TestRole");
        assert!(profile.can_assume_role());
    }

    #[test]
    fn profile_auth_names_are_stable() {
        assert_eq!(ProfileAuth::IamUser.as_str(), "iam_user");
        assert_eq!(ProfileAuth::Role.as_str(), "role");
        assert_eq!(ProfileAuth::Sso.as_str(), "sso");
    }

    #[test]
    fn test_builder() {
        let profile = Profile::new("prod")
            .with_role_arn_raw("arn:aws:iam::123456789012:role/MyRole")
            .with_mfa_serial_raw("arn:aws:iam::123456789012:mfa/user")
            .with_region_raw("ap-northeast-1")
            .with_duration_seconds(3600);

        assert_eq!(profile.name(), "prod");
        assert!(profile.can_assume_role());
        assert!(profile.requires_mfa());
        assert_eq!(profile.region_raw(), Some("ap-northeast-1"));
        assert_eq!(profile.duration_seconds(), Some(3600));
    }

    #[test]
    fn test_account_id() {
        let profile = Profile::new("test");
        assert!(profile.account_id().is_none());

        let profile = profile.with_role_arn_raw("arn:aws:iam::123456789012:role/TestRole");
        assert_eq!(profile.account_id(), Some("123456789012"));
    }

    #[test]
    fn test_mutable_setters() {
        let mut profile = Profile::new("test");
        profile.set_role_arn("arn:aws:iam::123456789012:role/TestRole");
        profile.set_source_profile("default");
        profile.set_mfa_serial("arn:aws:iam::123456789012:mfa/user");
        profile.set_region("us-east-1");
        profile.set_duration_seconds(7200);

        assert!(profile.can_assume_role());
        assert!(profile.requires_mfa());
        assert_eq!(profile.source_profile(), Some("default"));
        let mut own_keys = Profile::new("own");
        own_keys.set_source_profile("default");
        assert_eq!(own_keys.source_profile(), None);
        assert_eq!(profile.region_raw(), Some("us-east-1"));
        assert_eq!(profile.duration_seconds(), Some(7200));
    }
}
