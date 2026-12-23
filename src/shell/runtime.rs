//! Runtime - Dependency Injection Container
//!
//! This module provides the runtime environment for executing workflows.
//! It holds all the dependencies needed to execute side effects.
//!
//! ## Design
//!
//! The Runtime follows the "Dependency Injection Container" pattern:
//! - All dependencies are expressed as trait objects (ports)
//! - Production and test implementations are interchangeable
//! - Dependencies are resolved at application startup

use std::sync::Arc;

use crate::adapters::auth::OnePasswordManager;
use crate::adapters::aws::sts::service::StsService;
use crate::adapters::config::{Config, OnePasswordConfig};
use crate::domain::types::Profile;
use crate::ports::{MfaProvider, StsOperations};
use crate::shell::mfa_prompt::TerminalPrompt;
use crate::workflows::common::MfaCodeSource;

/// Dependency Injection Container
///
/// Holds all dependencies needed for workflow execution.
/// Use `Runtime::from_config()` for real operations,
/// or `Runtime::test()` for testing with mocks.
pub struct Runtime {
    /// STS operations port
    pub sts: Arc<dyn StsOperations>,

    /// Where an MFA code comes from: the first source that has one gives it.
    pub mfa_sources: Vec<(MfaCodeSource, Arc<dyn MfaProvider>)>,

    /// Application configuration
    pub config: Arc<Config>,
    pub session_cache: Arc<dyn crate::ports::SessionCache>,
}

impl Runtime {
    /// Create a runtime from a configuration: real STS client, MFA codes from
    /// 1Password and then from the terminal, session cache
    /// backend per configuration.
    pub async fn from_config(config: Config, profile: &Profile) -> Self {
        let sts: Arc<dyn StsOperations> = Arc::new(StsService::from_config(&config, profile).await);

        Self {
            session_cache: crate::adapters::session_cache::create_session_cache(
                config.aws.session_cache.enabled,
            ),
            mfa_sources: mfa_sources(&config.onepassword, sts.clone()),
            sts,
            config: Arc::new(config),
        }
    }

    /// Create a test runtime with mock dependencies
    #[cfg(test)]
    pub fn test(sts: impl StsOperations + 'static, mfa: impl MfaProvider + 'static) -> Self {
        Self {
            session_cache: Arc::new(crate::adapters::session_cache::DisabledSessionCache),
            sts: Arc::new(sts),
            mfa_sources: vec![(MfaCodeSource::Provider, Arc::new(mfa))],
            config: Arc::new(Config::default()),
        }
    }
}

/// 1Password, then the person at the terminal.
fn mfa_sources(
    op_config: &OnePasswordConfig,
    sts: Arc<dyn StsOperations>,
) -> Vec<(MfaCodeSource, Arc<dyn MfaProvider>)> {
    let onepassword = OnePasswordManager::new(op_config.clone());
    vec![
        (MfaCodeSource::Provider, Arc::new(onepassword)),
        (MfaCodeSource::Person, Arc::new(TerminalPrompt { sts })),
    ]
}
