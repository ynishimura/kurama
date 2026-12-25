//! The AWS SDK configuration for STS: profile, region and the keys the SDK does not get itself; inherited `AWS_*` variables are cleared here, at the SDK boundary.

use crate::console::progress;
use crate::domain::functions::export::AWS_ENV_VARS;
use crate::domain::types::SsoPortal;
use aws_config::identity::IdentityCache;
use aws_config::timeout::TimeoutConfig;
use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_credential_types::provider::{ProvideCredentials, SharedCredentialsProvider};
use std::time::Duration;
use tracing::{debug, info};

/// How long a server of AWS may say nothing to a request. An attempt timeout
/// would count the time a person takes to approve the read of the keys too.
pub const SILENCE: Duration = Duration::from_secs(30);

/// Longer than anyone leaves a 1Password prompt open.
const A_PERSON: Duration = Duration::from_secs(60 * 60);

pub struct AwsConfigBuilder {
    profile: Option<String>,
    region: Option<String>,
    behavior_version: BehaviorVersion,
    keys: Option<SharedCredentialsProvider>,
}

impl Default for AwsConfigBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl AwsConfigBuilder {
    /// Create a new builder with default settings
    pub fn new() -> Self {
        Self {
            profile: None,
            region: None,
            behavior_version: BehaviorVersion::latest(),
            keys: None,
        }
    }

    /// The settings of the requests to IAM Identity Center for the SSO profile
    /// `profile`. Before there is one they are those of a name no profile has:
    /// where a login goes is not for `default` to say.
    pub fn of_portal(profile: Option<&str>, portal: &SsoPortal) -> Self {
        Self::new()
            .with_profile(profile.unwrap_or_default())
            .with_region(Some(&portal.region))
    }

    /// Clear AWS credential environment variables
    ///
    /// This MUST be called immediately before AWS SDK config is built
    /// to prevent stale credentials from being picked up.
    ///
    /// Uses the shared `AWS_ENV_VARS` list from `domain::functions::export`
    /// to ensure consistency with export/unset operations.
    fn clear_aws_env_vars() -> usize {
        let mut cleared = 0;
        for var in AWS_ENV_VARS {
            if std::env::var(var).is_ok() {
                debug!(var = %var, "Clearing AWS env var before SDK init");
                // SAFETY: called on the way into the SDK, before the runtime
                // this process builds has a second thread that reads the
                // environment.
                unsafe { std::env::remove_var(var) };
                cleared += 1;
            }
        }
        if cleared > 0 {
            progress!("# Cleared {cleared} AWS environment variable(s)");
        }
        cleared
    }

    /// Set the AWS profile; without one the SDK takes `default`.
    pub fn with_profile(mut self, profile: &str) -> Self {
        self.profile = Some(profile.to_owned());
        self
    }

    /// Set the region; `None` leaves it to the SDK, which reads it from the
    /// profile and then from the profile's `source_profile`.
    pub fn with_region(mut self, region: Option<&str>) -> Self {
        self.region = region.map(str::to_owned);
        self
    }

    /// Sign with these keys (a 1Password item's, a profile's own), not with what
    /// the SDK gets for the profile.
    pub fn with_keys(mut self, keys: impl ProvideCredentials + 'static) -> Self {
        self.keys = Some(SharedCredentialsProvider::new(keys));
        self
    }

    /// Build the AWS SDK configuration
    pub async fn build(self) -> SdkConfig {
        // CRITICAL: Clear AWS environment variables RIGHT BEFORE building SDK config
        // This ensures the SDK doesn't pick up stale credentials from environment
        Self::clear_aws_env_vars();

        info!(
            profile = ?self.profile,
            has_keys = self.keys.is_some(),
            "Building AWS SDK configuration"
        );

        // The SDK keeps its own limit for the connection.
        let timeouts = TimeoutConfig::builder().read_timeout(SILENCE).build();
        let mut loader = aws_config::defaults(self.behavior_version).timeout_config(timeouts);

        if let Some(profile) = &self.profile {
            debug!(profile = %profile, "Setting AWS profile");
            loader = loader.profile_name(profile);
        }
        if let Some(region) = self.region {
            loader = loader.region(Region::new(region));
        }

        if let Some(provider) = self.keys {
            // The SDK gives a provider seconds; a person takes longer to
            // approve a read, and `op` has a deadline of its own.
            loader = loader
                .credentials_provider(provider)
                .identity_cache(IdentityCache::lazy().load_timeout(A_PERSON).build());
        }

        debug!("Loading AWS SDK configuration...");
        let config = loader.load().await;

        info!(
            region = ?config.region().map(|r| r.as_ref()),
            has_credentials_provider = config.credentials_provider().is_some(),
            "AWS SDK configuration built successfully"
        );

        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;
    use serial_test::serial;

    #[test]
    #[serial]
    fn clears_legacy_switching_vars_but_preserves_ca_bundle() {
        test_env::set("AWS_DEFAULT_PROFILE", "legacy");
        test_env::set("AWS_CREDENTIAL_EXPIRATION", "legacy-expiration");

        AwsConfigBuilder::clear_aws_env_vars();

        assert!(std::env::var("AWS_DEFAULT_PROFILE").is_err());
        assert!(std::env::var("AWS_CREDENTIAL_EXPIRATION").is_err());
        assert!(!AWS_ENV_VARS.contains(&"AWS_CA_BUNDLE"));
    }

    /// An attempt or an operation timeout would also end the approval of a read
    /// in 1Password, which the SDK waits for inside both.
    #[tokio::test]
    #[serial]
    async fn a_silent_server_has_a_time_limit_and_a_person_has_none() {
        let config = AwsConfigBuilder::new()
            .with_region(Some("us-east-1"))
            .build()
            .await;
        let timeouts = config.timeout_config().unwrap();
        assert_eq!(timeouts.read_timeout(), Some(Duration::from_secs(30)));
        assert!(timeouts.connect_timeout().is_some());
        assert_eq!(timeouts.operation_timeout(), None);
        assert_eq!(timeouts.operation_attempt_timeout(), None);
    }

    #[test]
    fn test_builder_fluent_interface() {
        let builder = AwsConfigBuilder::new().with_profile("test");
        // Test that builder pattern works
        assert!(builder.profile.is_some());
        assert_eq!(builder.profile.as_ref().unwrap(), "test");
    }
}
