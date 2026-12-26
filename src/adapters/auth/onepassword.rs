//! The 1Password CLI (`op`) adapter: TOTP codes for the `MfaProvider` port and AWS access keys read from an item.

use crate::adapters::auth::op_cli::OpCli;
use crate::adapters::config::OnePasswordConfig;
use crate::adapters::error::CoreError;
use crate::domain::functions::onepassword::{
    ItemGetOutput, OnePasswordErrorKind, OpItem, build_error_message, build_item_get_args,
    classify_error, find_field_value, find_otp_value, is_valid_otp, parse_op_item,
};
use crate::ports::mfa::{MfaError, MfaProvider};
use anyhow::Result;
use async_trait::async_trait;
use tracing::{debug, info, warn};

use crate::console::progress_once;

/// AWS credentials retrieved from 1Password
#[derive(Clone)]
pub struct OnePasswordAwsCredentials {
    pub access_key_id: String,
    pub secret_access_key: String,
}

impl std::fmt::Debug for OnePasswordAwsCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnePasswordAwsCredentials")
            .field("access_key_id", &"[REDACTED]")
            .field("secret_access_key", &"[REDACTED]")
            .finish()
    }
}

/// Trait for 1Password CLI operations (allows mocking in tests)
#[async_trait]
pub trait OnePasswordCli: Send + Sync {
    /// The output of the CLI; an error is that it did not start or did not
    /// end in time (`TimedOut`).
    async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output>;
}

/// Real implementation: every call goes through [`OpCli`], which carries the
/// path, the service account token and the deadline.
pub struct RealOnePasswordCli {
    op: OpCli,
}

#[async_trait]
impl OnePasswordCli for RealOnePasswordCli {
    async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
        self.op.run(args).await
    }
}

pub struct OnePasswordManager<C: OnePasswordCli = RealOnePasswordCli> {
    config: OnePasswordConfig,
    cli: C,
}

impl OnePasswordManager<RealOnePasswordCli> {
    pub fn new(config: OnePasswordConfig) -> Self {
        let op = OpCli::from_config(&config);
        Self {
            config,
            cli: RealOnePasswordCli { op },
        }
    }
}

impl<C: OnePasswordCli> OnePasswordManager<C> {
    /// Create a new manager with a custom CLI implementation
    #[cfg(test)]
    pub fn with_cli(config: OnePasswordConfig, cli: C) -> Self {
        Self { config, cli }
    }

    /// AWS credentials (access_key_id and secret_access_key) from 1Password.
    pub async fn get_aws_credentials(
        &self,
        item_name: &str,
    ) -> Result<OnePasswordAwsCredentials, CoreError> {
        debug!(
            item_name = %item_name,
            cli_path = %self.config.cli_path,
            "Attempting to get AWS credentials from 1Password"
        );

        let item = self.item_json(item_name).await?;

        debug!(
            item_name = %item_name,
            fields_count = item.fields.len(),
            "Parsed 1Password item, searching for credential fields"
        );

        // Extract credentials using configured field names with functional composition
        let access_key_field = &self.config.field_names.access_key_id;
        let secret_key_field = &self.config.field_names.secret_access_key;

        let field = |name: &str| {
            find_field_value(&item.fields, name).ok_or_else(|| {
                CoreError::onepassword_error(format!(
                    "Field '{}' not found in 1Password item '{}'",
                    name, item_name
                ))
            })
        };
        let access_key_id = field(access_key_field)?;
        let secret_access_key = field(secret_key_field)?;
        info!(item_name = %item_name, "Successfully found AWS credentials");
        Ok(OnePasswordAwsCredentials {
            access_key_id,
            secret_access_key,
        })
    }

    /// `op item get --format json`: the whole item, or why it could not be read.
    async fn item_json(&self, item_name: &str) -> Result<OpItem, CoreError> {
        debug!(
            cli_path = %self.config.cli_path,
            item_name = %item_name,
            "Executing 1Password CLI to fetch item"
        );
        let args =
            build_item_get_args(item_name, self.config.vault.as_deref(), ItemGetOutput::Json);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = self.cli.execute(&args).await.map_err(|e| {
            warn!(
                cli_path = %self.config.cli_path,
                item_name = %item_name,
                error = %e,
                "Failed to execute 1Password CLI"
            );
            if e.kind() != std::io::ErrorKind::TimedOut {
                return CoreError::onepassword_error(format!(
                    "the 1Password CLI ({}) is not installed or cannot be run",
                    self.config.cli_path
                ));
            }
            CoreError::onepassword_error(format!(
                "Failed to execute 1Password CLI: {}\n\
                    cli_path: {}\n\
                    Please check:\n\
                    - Are you signed in to 1Password? (op signin)\n\
                    - Does item '{}' exist?",
                e, self.config.cli_path, item_name
            ))
        })?;

        debug!(
            exit_code = ?output.status.code(),
            stdout_len = output.stdout.len(),
            stderr_len = output.stderr.len(),
            "1Password CLI command completed"
        );

        if !output.status.success() {
            let error_msg = String::from_utf8_lossy(&output.stderr);
            warn!(
                item_name = %item_name,
                exit_code = ?output.status.code(),
                stderr = %error_msg,
                "1Password CLI returned error"
            );
            return Err(self.create_detailed_error(item_name, &error_msg));
        }

        parse_op_item(&output.stdout).map_err(|e| {
            warn!(
                item_name = %item_name,
                error = %e,
                "Failed to parse 1Password JSON response"
            );
            CoreError::other(format!(
                "Failed to parse 1Password response.\n\
                Item: {}\n\
                Error: {}\n\
                Please verify that the 1Password item format is correct.",
                item_name, e
            ))
        })
    }

    /// Create detailed error message for common 1Password errors
    /// Uses pure functions from domain layer for error classification
    fn create_detailed_error(&self, item_name: &str, error_msg: &str) -> CoreError {
        let error_kind = classify_error(error_msg);
        let message = build_error_message(&error_kind, item_name, error_msg);
        CoreError::onepassword_error(message)
    }

    pub async fn get_mfa_token(&self, mfa_serial: &str) -> Result<Option<String>, CoreError> {
        debug!(
            mfa_serial = %mfa_serial,
            cli_path = %self.config.cli_path,
            "Attempting to get MFA token from 1Password"
        );

        let Some(item_name) = self.config.code_item(mfa_serial) else {
            debug!(mfa_serial = %mfa_serial, "No 1Password item is configured for the MFA serial");
            return Ok(None);
        };

        debug!(
            mfa_serial = %mfa_serial,
            item_name = %item_name,
            "Looking up MFA token for 1Password item"
        );
        // A failure of a CLI that runs (not signed in, missing item, no OTP
        // field) is a provider error the user must act on; without an item or
        // the CLI a person is asked (`Ok(None)`).
        self.fetch_totp(item_name)
            .await
            .inspect(|code| {
                info!(
                    item_name = %item_name,
                    mfa_serial = %mfa_serial,
                    found = code.is_some(),
                    "Asked 1Password for the MFA token"
                );
            })
            .inspect_err(|e| {
                warn!(
                    item_name = %item_name,
                    mfa_serial = %mfa_serial,
                    error = %e,
                    "Failed to retrieve MFA token from 1Password"
                );
            })
    }

    /// The current code of the item; `None` when the CLI cannot be run.
    async fn fetch_totp(&self, item_name: &str) -> Result<Option<String>, CoreError> {
        let otp_args =
            build_item_get_args(item_name, self.config.vault.as_deref(), ItemGetOutput::Otp);
        let otp_args: Vec<&str> = otp_args.iter().map(String::as_str).collect();
        // A deadline is per invocation, so a fallback would wait for it twice.
        // Its message already says what to do; `cli_error` would bury it under
        // advice that needs the terminal this run does not have.
        let direct = match self.cli.execute(&otp_args).await {
            Ok(output) => output,
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                return Err(CoreError::onepassword_error(error.to_string()));
            }
            Err(_) => {
                let cli = &self.config.cli_path;
                progress_once!(
                    "# no MFA code from 1Password: {cli} is not installed or cannot be run"
                );
                return Ok(None);
            }
        };
        if direct.status.success() {
            let code = String::from_utf8_lossy(&direct.stdout).trim().to_string();
            if is_valid_otp(&code) {
                return Ok(Some(code));
            }
        } else {
            // A session that is locked or an item that is not there is so for
            // the next call as well.
            let error = String::from_utf8_lossy(&direct.stderr);
            if classify_error(&error) != OnePasswordErrorKind::Other {
                return Err(self.create_detailed_error(item_name, &error));
            }
        }

        // An item that gives no code to `--otp` can hold one in its fields.
        let item = self.item_json(item_name).await?;
        find_otp_value(&item.fields).map(Some).ok_or_else(|| {
            CoreError::onepassword_error(format!(
                "1Password item '{item_name}' has no one-time password of 6 digits"
            ))
        })
    }
}

/// Implementation of MfaProvider port for OnePasswordManager
///
/// This allows OnePasswordManager to be used through the port abstraction,
/// enabling dependency injection and easier testing.
#[async_trait]
impl<C: OnePasswordCli> MfaProvider for OnePasswordManager<C> {
    async fn get_token(
        &self,
        mfa_serial: &str,
        _rejected: bool,
    ) -> Result<Option<String>, MfaError> {
        (self.get_mfa_token(mfa_serial).await)
            .map_err(|error| MfaError::ProviderError(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    /// Mock CLI for testing
    struct MockOnePasswordCli {
        available: bool,
        credentials_response: Option<OnePasswordAwsCredentials>,
        totp_response: Option<String>,
        error_message: Option<String>,
    }

    impl MockOnePasswordCli {
        fn available() -> Self {
            Self {
                available: true,
                credentials_response: None,
                totp_response: None,
                error_message: None,
            }
        }

        fn unavailable() -> Self {
            Self {
                available: false,
                credentials_response: None,
                totp_response: None,
                error_message: None,
            }
        }

        fn with_credentials(mut self, access_key: &str, secret_key: &str) -> Self {
            self.credentials_response = Some(OnePasswordAwsCredentials {
                access_key_id: access_key.to_string(),
                secret_access_key: secret_key.to_string(),
            });
            self
        }

        fn with_totp(mut self, token: &str) -> Self {
            self.totp_response = Some(token.to_string());
            self
        }

        fn with_error(mut self, message: &str) -> Self {
            self.error_message = Some(message.to_string());
            self
        }
    }

    #[async_trait]
    impl OnePasswordCli for MockOnePasswordCli {
        async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
            if !self.available {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            // Check if this is an error case
            if let Some(ref error_msg) = self.error_message {
                return Ok(std::process::Output {
                    status: ExitStatus::from_raw(256), // exit code 1
                    stdout: vec![],
                    stderr: error_msg.as_bytes().to_vec(),
                });
            }

            // Check if this is an OTP request
            if args.contains(&"--otp") {
                if let Some(ref token) = self.totp_response {
                    return Ok(std::process::Output {
                        status: ExitStatus::from_raw(0),
                        stdout: token.as_bytes().to_vec(),
                        stderr: vec![],
                    });
                }
                // Return empty for OTP, will fall back to JSON parsing
                return Ok(std::process::Output {
                    status: ExitStatus::from_raw(256),
                    stdout: vec![],
                    stderr: b"No OTP configured".to_vec(),
                });
            }

            // JSON format request for credentials
            if args.contains(&"--format") && args.contains(&"json") {
                if let Some(ref creds) = self.credentials_response {
                    // Use default field names matching OnePasswordFieldNames::default()
                    let json = format!(
                        r#"{{
                            "fields": [
                                {{"label": "access_key_id", "value": "{}"}},
                                {{"label": "secret_access_key", "value": "{}"}}
                            ]
                        }}"#,
                        creds.access_key_id, creds.secret_access_key
                    );
                    return Ok(std::process::Output {
                        status: ExitStatus::from_raw(0),
                        stdout: json.into_bytes(),
                        stderr: vec![],
                    });
                }

                // Check if we have TOTP in JSON format
                if let Some(ref token) = self.totp_response {
                    let json = format!(
                        r#"{{
                            "fields": [
                                {{"label": "OTP", "value": "{}"}}
                            ]
                        }}"#,
                        token
                    );
                    return Ok(std::process::Output {
                        status: ExitStatus::from_raw(0),
                        stdout: json.into_bytes(),
                        stderr: vec![],
                    });
                }
            }

            // Default: item not found
            Ok(std::process::Output {
                status: ExitStatus::from_raw(256),
                stdout: vec![],
                stderr: b"could not find item".to_vec(),
            })
        }
    }

    /// Mock CLI that records every executed argument list.
    /// Cloning shares the same recording buffer.
    #[derive(Clone)]
    struct RecordingCli {
        calls: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        error: Option<&'static str>,
    }

    impl RecordingCli {
        fn new() -> Self {
            Self {
                calls: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
                error: None,
            }
        }

        fn failing(error: &'static str) -> Self {
            Self {
                error: Some(error),
                ..Self::new()
            }
        }

        fn recorded_calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl OnePasswordCli for RecordingCli {
        async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            if let Some(error) = self.error {
                return Ok(std::process::Output {
                    status: ExitStatus::from_raw(256),
                    stdout: vec![],
                    stderr: error.as_bytes().to_vec(),
                });
            }
            let json = r#"{
                "fields": [
                    {"label": "access_key_id", "value": "AKIATEST"},
                    {"label": "secret_access_key", "value": "secrettest"}
                ]
            }"#;
            Ok(std::process::Output {
                status: ExitStatus::from_raw(0),
                stdout: json.as_bytes().to_vec(),
                stderr: vec![],
            })
        }
    }

    fn create_test_config() -> OnePasswordConfig {
        use crate::adapters::config::onepassword::OnePasswordFieldNames;
        OnePasswordConfig {
            enabled: true,
            cli_path: "op".to_string(),
            item_name: "aws-default".to_string(),
            vault: None,
            mappings: HashMap::new(),
            field_names: OnePasswordFieldNames::default(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_missing_cli_is_named() {
        let config = create_test_config();
        let manager = OnePasswordManager::with_cli(config, MockOnePasswordCli::unavailable());

        let error = manager.get_aws_credentials("test-item").await.unwrap_err();
        assert!(error.to_string().contains("is not installed"), "{error}");
    }

    #[tokio::test]
    async fn test_get_aws_credentials_success() {
        let config = create_test_config();
        let mock_cli =
            MockOnePasswordCli::available().with_credentials("AKIAIOSFODNN7EXAMPLE", "secret123");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        let creds = manager.get_aws_credentials("test-item").await.unwrap();
        assert_eq!(creds.access_key_id, "AKIAIOSFODNN7EXAMPLE");
        assert_eq!(creds.secret_access_key, "secret123");
    }

    #[tokio::test]
    async fn test_get_aws_credentials_item_not_found() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available(); // No credentials set
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        assert!(
            manager
                .get_aws_credentials("nonexistent-item")
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn test_get_mfa_token_cli_unavailable() {
        let config = create_test_config();
        let manager = OnePasswordManager::with_cli(config, MockOnePasswordCli::unavailable());

        let result = manager
            .get_mfa_token("arn:aws:iam::123456789012:mfa/test")
            .await;
        assert!(result.is_ok());
        assert!(result.unwrap().is_none());
    }

    #[tokio::test]
    async fn test_get_mfa_token_success() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available().with_totp("654321");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        let result = manager
            .get_mfa_token("arn:aws:iam::123456789012:mfa/test")
            .await;
        assert!(result.is_ok());
        let token = result.unwrap().unwrap();
        assert_eq!(token, "654321");
    }

    #[tokio::test]
    async fn test_error_message_not_signed_in() {
        let config = create_test_config();
        let mock_cli =
            MockOnePasswordCli::available().with_error("not currently signed in to 1Password");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        let error = manager.get_aws_credentials("test-item").await.unwrap_err();
        assert!(error.to_string().contains("not signed in"), "{error}");
    }

    #[tokio::test]
    async fn test_error_message_session_expired() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available().with_error("session expired");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        let error = manager.get_aws_credentials("test-item").await.unwrap_err();
        assert!(error.to_string().contains("session has expired"), "{error}");
    }

    #[tokio::test]
    async fn test_custom_field_names() {
        use crate::adapters::config::onepassword::OnePasswordFieldNames;

        // Create config with custom field names
        let config = OnePasswordConfig {
            enabled: true,
            cli_path: "op".to_string(),
            item_name: "aws-default".to_string(),
            vault: None,
            mappings: HashMap::new(),
            field_names: OnePasswordFieldNames {
                access_key_id: "my_access_key".to_string(),
                secret_access_key: "my_secret_key".to_string(),
            },
            ..Default::default()
        };

        // Create a mock that returns credentials with custom field names
        struct CustomFieldMock;
        #[async_trait]
        impl OnePasswordCli for CustomFieldMock {
            async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
                if args.contains(&"--format") && args.contains(&"json") {
                    let json = r#"{
                        "fields": [
                            {"label": "my_access_key", "value": "AKIACUSTOM123"},
                            {"label": "my_secret_key", "value": "secretcustom456"}
                        ]
                    }"#;
                    return Ok(std::process::Output {
                        status: ExitStatus::from_raw(0),
                        stdout: json.as_bytes().to_vec(),
                        stderr: vec![],
                    });
                }
                Ok(std::process::Output {
                    status: ExitStatus::from_raw(256),
                    stdout: vec![],
                    stderr: b"not found".to_vec(),
                })
            }
        }

        let manager = OnePasswordManager::with_cli(config, CustomFieldMock);
        let creds = manager.get_aws_credentials("test-item").await.unwrap();
        assert_eq!(creds.access_key_id, "AKIACUSTOM123");
        assert_eq!(creds.secret_access_key, "secretcustom456");
    }

    #[tokio::test]
    async fn test_field_name_case_insensitive() {
        let config = create_test_config();

        // Create a mock that returns credentials with different case
        struct CaseInsensitiveMock;
        #[async_trait]
        impl OnePasswordCli for CaseInsensitiveMock {
            async fn execute(&self, args: &[&str]) -> std::io::Result<std::process::Output> {
                if args.contains(&"--format") && args.contains(&"json") {
                    // Use uppercase labels
                    let json = r#"{
                        "fields": [
                            {"label": "ACCESS_KEY_ID", "value": "AKIAUPPERCASE"},
                            {"label": "SECRET_ACCESS_KEY", "value": "secretupper"}
                        ]
                    }"#;
                    return Ok(std::process::Output {
                        status: ExitStatus::from_raw(0),
                        stdout: json.as_bytes().to_vec(),
                        stderr: vec![],
                    });
                }
                Ok(std::process::Output {
                    status: ExitStatus::from_raw(256),
                    stdout: vec![],
                    stderr: b"not found".to_vec(),
                })
            }
        }

        let manager = OnePasswordManager::with_cli(config, CaseInsensitiveMock);
        let creds = manager.get_aws_credentials("test-item").await.unwrap();
        assert_eq!(creds.access_key_id, "AKIAUPPERCASE");
        assert_eq!(creds.secret_access_key, "secretupper");
    }

    // =========================================================================
    // MfaProvider trait implementation tests
    // =========================================================================

    #[tokio::test]
    async fn test_mfa_provider_get_token_success() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available().with_totp("654321");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        // Test through the MfaProvider trait
        let result =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;
        assert!(result.is_ok());
        let token = result.unwrap();
        assert_eq!(token, Some("654321".to_string()));
    }

    #[tokio::test]
    async fn test_mfa_provider_get_token_returns_none_when_cli_unavailable() {
        let config = create_test_config();
        let manager = OnePasswordManager::with_cli(config, MockOnePasswordCli::unavailable());

        let result =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;
        assert!(result.is_ok());
        assert!(result.unwrap().is_none());
    }

    /// A person who dismissed the prompt is not shown it a second time for the
    /// fields of the item; an item without a one-time password is read.
    #[tokio::test]
    async fn a_refused_code_asks_1password_again_only_where_the_item_can_hold_one() {
        for (error, starts) in [
            ("You are not currently signed in.", 1),
            ("authorization prompt dismissed, please try again", 1),
            ("\"aws-default\" isn't an item.", 1),
            ("\"one-time password\" isn't a field in the \"aws\" item", 2),
        ] {
            let cli = RecordingCli::failing(error);
            let manager = OnePasswordManager::with_cli(create_test_config(), cli.clone());
            let said = manager.get_mfa_token("arn").await.unwrap_err().to_string();
            assert!(said.contains(error), "{said}");
            assert_eq!(cli.recorded_calls().len(), starts, "{error}");
        }
    }

    #[tokio::test]
    async fn a_serial_without_an_item_has_no_code_and_runs_no_op() {
        let cli = RecordingCli::new();
        let manager = OnePasswordManager::with_cli(OnePasswordConfig::default(), cli.clone());

        let code =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;

        assert!(matches!(code, Ok(None)), "{code:?}");
        assert!(cli.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_mfa_provider_get_token_fails_when_item_has_no_totp() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available().with_credentials("AKIAKEY", "a-secret");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        // The CLI works but the item is unusable: a provider error the user
        // must act on, not a silent fallback to manual entry.
        let result =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;
        let Err(MfaError::ProviderError(text)) = result else {
            panic!("{result:?}");
        };
        assert!(
            text.contains("1Password item 'aws-default' has no one-time password"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn an_account_op_does_not_find_keeps_the_words_of_op() {
        let mock_cli =
            MockOnePasswordCli::available().with_error("could not find account: account not found");
        let manager = OnePasswordManager::with_cli(create_test_config(), mock_cli);
        let result =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;
        let Err(MfaError::ProviderError(text)) = result else {
            panic!("{result:?}");
        };
        assert!(text.contains("could not find account"), "{text}");
        assert!(!text.starts_with("1Password item"), "{text}");
    }

    #[tokio::test]
    async fn test_mfa_provider_get_token_fails_when_not_signed_in() {
        let config = create_test_config();
        let mock_cli = MockOnePasswordCli::available()
            .with_error("[ERROR] You are not currently signed in. Please run 'op signin'");
        let manager = OnePasswordManager::with_cli(config, mock_cli);

        let result =
            MfaProvider::get_token(&manager, "arn:aws:iam::123456789012:mfa/test", false).await;
        assert!(
            matches!(result, Err(MfaError::ProviderError(_))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn test_vault_flag_added_to_credentials_fetch_when_configured() {
        let mut config = create_test_config();
        config.vault = Some("Agent".to_string());
        let cli = RecordingCli::new();
        let recorder = cli.clone();
        let manager = OnePasswordManager::with_cli(config, cli);

        manager.get_aws_credentials("test-item").await.unwrap();

        let calls = recorder.recorded_calls();
        assert_eq!(
            calls[0],
            vec![
                "item",
                "get",
                "test-item",
                "--format",
                "json",
                "--vault",
                "Agent"
            ]
        );
    }

    #[tokio::test]
    async fn test_vault_flag_absent_from_credentials_fetch_when_not_configured() {
        let config = create_test_config();
        let cli = RecordingCli::new();
        let recorder = cli.clone();
        let manager = OnePasswordManager::with_cli(config, cli);

        manager.get_aws_credentials("test-item").await.unwrap();

        let calls = recorder.recorded_calls();
        assert_eq!(
            calls[0],
            vec!["item", "get", "test-item", "--format", "json"]
        );
    }

    #[tokio::test]
    async fn test_vault_flag_added_to_otp_fetch_when_configured() {
        let mut config = create_test_config();
        config.vault = Some("Agent".to_string());
        let cli = RecordingCli::new();
        let recorder = cli.clone();
        let manager = OnePasswordManager::with_cli(config, cli);

        // Resolves to default item "aws-default"; OTP value is irrelevant here.
        let _ = manager
            .get_mfa_token("arn:aws:iam::123456789012:mfa/test")
            .await;

        let calls = recorder.recorded_calls();
        assert_eq!(
            calls[0],
            vec!["item", "get", "aws-default", "--otp", "--vault", "Agent"]
        );
        assert_eq!(
            calls[1],
            vec![
                "item",
                "get",
                "aws-default",
                "--format",
                "json",
                "--vault",
                "Agent"
            ]
        );
    }
}
