//! Stable error codes and exit codes.
//!
//! Every failure leaves the process through `main` as
//! `error[<CODE>]: <message>` on stderr, optionally followed by a `hint:` line,
//! and one of the exit codes [`ErrorCode::EXITS`] describes. That table is
//! the one statement of what an exit code means: `kurama --help` and
//! `kurama agent --json` print it.
//!
//! To find where a code comes from: `rg -n "<CODE>" src tests` lands on the
//! `as_str` arm here, the `classify` arm names the typed error, and the
//! scenario that pins it lives in `tests/scenarios/`.

use crate::adapters::aws::federation::FederationError;
use crate::adapters::browser::BrowserError;
use crate::adapters::config::Config;
use crate::adapters::config::input::InputError;
use crate::adapters::credential_store::choose_store;
use crate::adapters::edited_file::WriteError;
use crate::adapters::error::CoreError;
use crate::adapters::jq::JqFailed;
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::operation_request::OperationRequestError;
use crate::domain::functions::preset_render::PresetError;
use crate::domain::functions::step_functions::{Denied, RoleUnavailable};
use crate::domain::types::approval::Answer;
use crate::domain::types::database::{DbError, DbFailure, ServerError};
use crate::domain::types::dataset::{
    AD_HOC_TABLE, DataError, DataFormat, own_table_name, sql_identifier,
};
use crate::domain::types::s3_browse::{S3Error, S3Invalid};
use crate::domain::types::{NotKept, Remedy, SecretFailure};
use crate::ports::{
    HttpError, PastedKeyError, SecretError, SessionCacheError, StoreError, TokenStoreError,
};
use crate::shell::agent_policy::AgentPolicyDenied;
use crate::shell::api_error::{ApiError, RefusedByCopy, RefusedKey};
use crate::shell::cli::commands::connect_first::NotConnected;
use crate::shell::cli::executor::CliExecutorError;
use crate::shell::executor::ExecutorError;
use crate::shell::key_proof::KeyNotTried;
use crate::shell::oauth_executor::OAuthError;
use crate::stdout::OutputFailed;

const UNFINISHED_CHANGE_HINT: &str = "open the file once with a program that may write to it, for example `sqlite3 FILE .tables`: that undoes the change";

/// `strum::VariantArray` gives `ErrorCode::VARIANTS`, every code in
/// declaration order, which `kurama agent --json` groups by exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::VariantArray)]
pub enum ErrorCode {
    ProfileNotFound,
    ProfileInvalid,
    ConfigInvalid,
    KindUnsupported,
    MfaTokenUnavailable,
    MfaProviderFailed,
    SessionCacheError,
    StsAccessDenied,
    StsInvalidMfaToken,
    StsInvalidCredentials,
    StsRoleNotFound,
    StsMfaRequired,
    StsServiceError,
    FederationFailed,
    TerminalRequired,
    ExecFailed,
    OAuthLoginRequired,
    OAuthRejected,
    OAuthFailed,
    TokenStoreError,
    SecretUnavailable,
    SecretInvalid,
    SecretRejected,
    SecretFailed,
    ArgumentInvalid,
    ApiNotFound,
    ApiTargetRequired,
    ApiArgumentInvalid,
    ApiHttpError,
    ApiRequestFailed,
    ApiResponseTooLong,
    ApiPageUnusable,
    ApiSigningTargetRequired,
    ApiSpecRequired,
    ApiSpecUnavailable,
    ApiSpecInvalid,
    ApiOperationNotFound,
    ApiParameterMissing,
    ApiOutputFailed,
    JqError,
    OutputFailed,
    DataInvalid,
    DataFailed,
    DataRejected,
    DbInvalid,
    DbUnreachable,
    DbFailed,
    DbRejected,
    ConfigWriteFailed,
    PresetNotFound,
    BrowserFailed,
    S3Invalid,
    S3Rejected,
    S3Failed,
    Internal,
    AgentPolicyDenied,
    ApiIntrospectionRefused,
    ApiGraphqlError,
    AgentInstallFailed,
    McpListenFailed,
    ObsidianPathRefused,
    ObsidianUnavailable,
    ObsidianFailed,
    DiagnosisFailed,
    AwsCredentialsMissing,
    DiagnosisThrottled,
    DiagnosisSessionExpired,
    DiagnosisDenied,
}

/// A hint and what kind it is. The distinction is the point: text that is the
/// same every time cannot degrade without anyone noticing, and text read out
/// of an error can -- which is how a refusal once named every action kurama
/// knows instead of the one the role was missing, and passed every assertion
/// that looked for a piece of it.
enum Hint {
    /// This code needs no hint: the message already says everything.
    None,
    /// The same text every time.
    Fixed(&'static str),
    /// Built from the error. `Derived(None)` is the read finding nothing,
    /// which prints no hint rather than a general one that reads like one.
    Derived(Option<String>),
}

impl Hint {
    fn derived(text: String) -> Self {
        Self::Derived(Some(text))
    }

    /// How to see what an API answered, where the run did not print it.
    fn of_answer(error: &anyhow::Error) -> Self {
        let failure = error.downcast_ref::<ApiError>();
        match failure.and_then(ApiError::unprinted) {
            Some(answer) => Self::Fixed(answer.hint()),
            None => Self::None,
        }
    }
}

impl ErrorCode {
    /// What each exit code means.
    pub const EXITS: &'static [(u8, &'static str)] = &[
        (0, "success"),
        (
            1,
            "tool error: a bug, the network, an unexpected service response",
        ),
        (
            2,
            "usage: unknown profile, invalid configuration, bad arguments",
        ),
        (3, "a person must act; the `hint:` line says what"),
        (
            4,
            "the remote side rejected the request: AWS, an authorization server, an HTTP status outside 2xx",
        ),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProfileNotFound => "PROFILE_NOT_FOUND",
            Self::ProfileInvalid => "PROFILE_INVALID",
            Self::ConfigInvalid => "CONFIG_INVALID",
            Self::MfaTokenUnavailable => "MFA_TOKEN_UNAVAILABLE",
            Self::MfaProviderFailed => "MFA_PROVIDER_FAILED",
            Self::SessionCacheError => "SESSION_CACHE_ERROR",
            Self::StsAccessDenied => "STS_ACCESS_DENIED",
            Self::StsInvalidMfaToken => "STS_INVALID_MFA_TOKEN",
            Self::StsInvalidCredentials => "STS_INVALID_CREDENTIALS",
            Self::StsRoleNotFound => "STS_ROLE_NOT_FOUND",
            Self::StsMfaRequired => "STS_MFA_REQUIRED",
            Self::StsServiceError => "STS_SERVICE_ERROR",
            Self::FederationFailed => "FEDERATION_FAILED",
            Self::TerminalRequired => "TERMINAL_REQUIRED",
            Self::ExecFailed => "EXEC_FAILED",
            Self::KindUnsupported => "KIND_UNSUPPORTED",
            Self::OAuthLoginRequired => "OAUTH_LOGIN_REQUIRED",
            Self::OAuthRejected => "OAUTH_REJECTED",
            Self::OAuthFailed => "OAUTH_FAILED",
            Self::TokenStoreError => "TOKEN_STORE_ERROR",
            Self::SecretUnavailable => "SECRET_UNAVAILABLE",
            Self::SecretInvalid => "SECRET_INVALID",
            Self::SecretRejected => "SECRET_REJECTED",
            Self::SecretFailed => "SECRET_FAILED",
            Self::ArgumentInvalid => "ARGUMENT_INVALID",
            Self::ApiNotFound => "API_NOT_FOUND",
            Self::ApiTargetRequired => "API_TARGET_REQUIRED",
            Self::ApiArgumentInvalid => "API_ARGUMENT_INVALID",
            Self::ApiHttpError => "API_HTTP_ERROR",
            Self::ApiRequestFailed => "API_REQUEST_FAILED",
            Self::ApiResponseTooLong => "API_RESPONSE_TOO_LONG",
            Self::ApiPageUnusable => "API_PAGE_UNUSABLE",
            Self::ApiSigningTargetRequired => "API_SIGNING_TARGET_REQUIRED",
            Self::ApiSpecRequired => "API_SPEC_REQUIRED",
            Self::ApiSpecUnavailable => "API_SPEC_UNAVAILABLE",
            Self::ApiSpecInvalid => "API_SPEC_INVALID",
            Self::ApiOperationNotFound => "API_OPERATION_NOT_FOUND",
            Self::ApiParameterMissing => "API_PARAMETER_MISSING",
            Self::ApiOutputFailed => "API_OUTPUT_FAILED",
            Self::JqError => "JQ_ERROR",
            Self::OutputFailed => "OUTPUT_FAILED",
            Self::DataInvalid => "DATA_INVALID",
            Self::DataFailed => "DATA_FAILED",
            Self::DataRejected => "DATA_REJECTED",
            Self::DbInvalid => "DB_INVALID",
            Self::DbUnreachable => "DB_UNREACHABLE",
            Self::DbFailed => "DB_FAILED",
            Self::DbRejected => "DB_REJECTED",
            Self::ConfigWriteFailed => "CONFIG_WRITE_FAILED",
            Self::PresetNotFound => "PRESET_NOT_FOUND",
            Self::BrowserFailed => "BROWSER_FAILED",
            Self::S3Invalid => "S3_INVALID",
            Self::S3Rejected => "S3_REJECTED",
            Self::S3Failed => "S3_FAILED",
            Self::Internal => "INTERNAL",
            Self::AgentPolicyDenied => "AGENT_POLICY_DENIED",
            Self::ApiIntrospectionRefused => "API_INTROSPECTION_REFUSED",
            Self::ApiGraphqlError => "API_GRAPHQL_ERROR",
            Self::AgentInstallFailed => "AGENT_INSTALL_FAILED",
            Self::McpListenFailed => "MCP_LISTEN_FAILED",
            Self::ObsidianPathRefused => "OBSIDIAN_PATH_REFUSED",
            Self::ObsidianUnavailable => "OBSIDIAN_UNAVAILABLE",
            Self::ObsidianFailed => "OBSIDIAN_FAILED",
            Self::DiagnosisFailed => "DIAGNOSIS_FAILED",
            Self::AwsCredentialsMissing => "AWS_CREDENTIALS_MISSING",
            Self::DiagnosisThrottled => "DIAGNOSIS_THROTTLED",
            Self::DiagnosisSessionExpired => "DIAGNOSIS_SESSION_EXPIRED",
            Self::DiagnosisDenied => "DIAGNOSIS_DENIED",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Self::ProfileNotFound
            | Self::ProfileInvalid
            | Self::ConfigInvalid
            | Self::KindUnsupported
            | Self::TerminalRequired
            | Self::ExecFailed
            | Self::ArgumentInvalid
            | Self::ApiNotFound
            | Self::ApiTargetRequired
            | Self::ApiArgumentInvalid
            | Self::ApiSigningTargetRequired
            | Self::ApiSpecRequired
            | Self::ApiSpecInvalid
            | Self::ApiOperationNotFound
            | Self::ApiParameterMissing
            | Self::DataInvalid
            | Self::SecretInvalid
            | Self::DbInvalid
            | Self::PresetNotFound
            | Self::S3Invalid
            | Self::ObsidianPathRefused => 2,
            Self::MfaTokenUnavailable
            | Self::MfaProviderFailed
            | Self::SessionCacheError
            | Self::OAuthLoginRequired
            | Self::TokenStoreError
            | Self::SecretUnavailable
            | Self::AgentPolicyDenied
            | Self::ObsidianUnavailable
            | Self::AwsCredentialsMissing => 3,
            Self::StsAccessDenied
            | Self::StsInvalidMfaToken
            | Self::StsInvalidCredentials
            | Self::StsRoleNotFound
            | Self::StsMfaRequired
            | Self::FederationFailed
            | Self::OAuthRejected
            | Self::ApiHttpError
            | Self::DataRejected
            | Self::SecretRejected
            | Self::DbRejected
            | Self::S3Rejected
            | Self::ApiIntrospectionRefused
            | Self::ApiGraphqlError
            | Self::DiagnosisSessionExpired
            | Self::DiagnosisDenied => 4,
            Self::StsServiceError
            | Self::OAuthFailed
            | Self::ApiRequestFailed
            | Self::ApiResponseTooLong
            | Self::ApiPageUnusable
            | Self::ApiSpecUnavailable
            | Self::ApiOutputFailed
            | Self::JqError
            | Self::OutputFailed
            | Self::Internal
            | Self::DataFailed
            | Self::SecretFailed
            | Self::DbUnreachable
            | Self::DbFailed
            | Self::ConfigWriteFailed
            | Self::AgentInstallFailed
            | Self::McpListenFailed
            | Self::ObsidianFailed
            | Self::DiagnosisFailed
            | Self::DiagnosisThrottled
            | Self::BrowserFailed
            | Self::S3Failed => 1,
        }
    }

    /// The configuration file in use, so a hint names what kurama really read.
    fn config_file() -> String {
        Config::config_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "~/.config/kurama/config.toml".to_string())
    }

    /// What a person has to do before retrying, for exit code 3 and usage
    /// errors. `error` supplies the profile name where the hint names one.
    pub fn hint(self, error: &anyhow::Error) -> Option<String> {
        let hint = match self.hint_of(error) {
            Hint::None => None,
            Hint::Fixed(text) => Some(text.to_owned()),
            Hint::Derived(text) => text,
        };
        let old_copy = error
            .downcast_ref()
            .map(|RefusedByCopy(api)| refetch_hint(api));
        let hints: Vec<String> = hint.into_iter().chain(old_copy).collect();
        (!hints.is_empty()).then(|| hints.join("; "))
    }

    /// The hint and what kind it is. A `Fixed` hint is the same text every
    /// time this code is printed and cannot quietly stop being right; a
    /// `Derived` one is read out of the error, so what it does when the read
    /// finds nothing is behaviour, and `tests/architecture/` asks a scenario
    /// to have seen it.
    fn hint_of(self, error: &anyhow::Error) -> Hint {
        use crate::domain::types::dataset::DataError;
        if let Some(hint) = error.chain().find_map(s3_hint) {
            return Hint::derived(hint.to_owned());
        }
        if let Some(error) = error.chain().find_map(find_pasted_key_error) {
            return Hint::derived(error.hint());
        }
        if let Some(refused) = error.chain().find_map(find_refused_key) {
            return Hint::derived(refused.hint());
        }
        if let Some(not_tried) = error.downcast_ref::<KeyNotTried>() {
            return Hint::derived(not_tried.hint());
        }
        if let Some(not_connected) = error.downcast_ref::<NotConnected>() {
            return Hint::derived(not_connected.hint());
        }
        if let Some(ExecutorError::SessionDenied { profile, .. }) = find_executor_error(error) {
            return Hint::derived(format!(
                "a role may ask for a newer MFA session than the cached one: `kurama login --force {}` starts one",
                shell_quote(profile)
            ));
        }
        if let Some(role) = error.downcast_ref::<RoleUnavailable>() {
            return Hint::derived(format!(
                "a person runs `kurama exec {} -- true`, which shows why",
                shell_quote(&role.profile)
            ));
        }
        match error
            .chain()
            .find_map(|cause| cause.downcast_ref::<DataError>())
        {
            Some(DataError::Invalid(reason)) => {
                return Hint::Derived(reason.hint().map(str::to_owned));
            }
            Some(DataError::S3OtherRegion { bucket_region, .. }) => {
                return Hint::derived(format!(
                    "use --region {bucket_region} (or region in [s3.*] / [data.*]), or name no region so kurama follows the bucket's"
                ));
            }
            Some(DataError::S3Redirected { .. }) => {
                return Hint::Fixed(
                    "set --region (or region in [s3.*] / [data.*]) to the bucket's region; `aws s3api head-bucket` reports it as BucketRegion",
                );
            }
            Some(DataError::LeadingLines { .. }) => {
                return Hint::Fixed(
                    "without --header and --delimiter (header and delimiter in [data.*]) it is read without those lines, and a note counts them",
                );
            }
            Some(DataError::Sqlite { path, source, .. }) => {
                return match source {
                    DbError::Failed(DbFailure::Locked) => {
                        Hint::Fixed("another process is writing to the file; try again")
                    }
                    DbError::Failed(DbFailure::UnfinishedChange) => {
                        Hint::Fixed(UNFINISHED_CHANGE_HINT)
                    }
                    DbError::Failed(DbFailure::UnreadableValue { .. }) => Hint::derived(format!(
                        "`kurama db {} --query SQL` reads the table without that column",
                        shell_quote(path)
                    )),
                    // The message says it, and what a hint of `kurama db` says is about that.
                    DbError::Invalid(_)
                    | DbError::Unreachable(_)
                    | DbError::TunnelUnavailable(_)
                    | DbError::CertificateName(_)
                    | DbError::Rejected(_)
                    | DbError::Failed(_)
                    | DbError::Io { .. } => Hint::Derived(None),
                };
            }
            // The code's own hint, below, or none: the message says it.
            Some(
                DataError::Sql(_)
                | DataError::Engine(_)
                | DataError::Refused(_)
                | DataError::BrokenRow
                | DataError::Timeout(_)
                | DataError::Interrupted(_)
                | DataError::Incomplete
                | DataError::S3Rejected(_)
                | DataError::S3Failed
                | DataError::Changed
                | DataError::Io(_)
                | DataError::InputIo { .. },
            )
            | None => {}
        }
        if let Some(error) = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<DbError>())
        {
            use crate::domain::types::database::StatementEnd;
            return Hint::Derived(match error {
                DbError::Invalid(reason) => reason.hint().map(str::to_owned),
                DbError::Unreachable(_) => Some(
                    "check the host, the port and that the database accepts connections from here; no statement was sent"
                        .to_owned(),
                ),
                DbError::CertificateName(_) => Some(
                    "in the [db.*] section, set host to a name the certificate carries; tls = \"verify-ca\" does not check the name and is only for a server a person confirms is known under another one"
                        .to_owned(),
                ),
                DbError::TunnelUnavailable(_) => Some(
                    "the bastion is what could not be reached, not the database: check that its SSM agent is online and that the tunnel names the right instance; no statement was sent"
                        .to_owned(),
                ),
                DbError::Rejected(server) if server.needs_a_parameter_cast() => Some(
                    "a parameter is sent as text; write the cast the column needs in the statement, for example $1::int or $1::date"
                        .to_owned(),
                ),
                // Its message lists the tables, and the missing one can be a file.
                DbError::Rejected(ServerError {
                    joinable: Some(file),
                    ..
                }) if DataFormat::from_path(file) == Some(DataFormat::Sqlite) => {
                    Some(format!(
                        "`kurama data {} events.csv --query SQL` joins the tables of this file with CSV, JSONL and Parquet files, there as {}.TABLE",
                        shell_quote(file),
                        sql_identifier(own_table_name(file).unwrap_or(AD_HOC_TABLE))
                    ))
                }
                DbError::Rejected(server) => Some(match server.next_operation() {
                    Some(operation) => format!(
                        "the database refused the name; run the same database with --{} to see what it has",
                        operation.as_str()
                    ),
                    None => "the database refused the statement; its own message is above".to_owned(),
                }),
                DbError::Failed(DbFailure::Locked) => Some(
                    "another process held the file for the whole wait; retry, or raise --timeout"
                        .to_owned(),
                ),
                DbError::Failed(DbFailure::UnfinishedChange) => {
                    Some(UNFINISHED_CHANGE_HINT.to_owned())
                }
                DbError::Failed(DbFailure::AffectedRowsLimit { .. }) => Some(
                    "narrow the statement, or raise max_affected_rows when the count is intended"
                        .to_owned(),
                ),
                DbError::Failed(DbFailure::CommitUnknown) => Some(
                    "read the rows the change touched to see what the database kept; do not send it again blindly"
                        .to_owned(),
                ),
                DbError::Failed(
                    DbFailure::Timeout {
                        end: StatementEnd::NotCommitted,
                        ..
                    }
                    | DbFailure::Interrupted {
                        end: StatementEnd::NotCommitted,
                    },
                ) => Some(
                    "the database rolls the change back when it sees the connection closed, and can hold its locks until then; read the rows before you send it again"
                        .to_owned(),
                ),
                DbError::Failed(DbFailure::Incomplete) => Some(
                    "the partial result is on stdout; narrow the statement, or raise --max-rows / --max-result-bytes to get the rest"
                        .to_owned(),
                ),
                DbError::Failed(DbFailure::ReturnedRowsCut) => Some(
                    "some of the rows are on stdout; do not run it again, read the rows with --query"
                        .to_owned(),
                ),
                DbError::Failed(DbFailure::UnsupportedType { .. }) => {
                    Some("cast the column to text in the statement".to_owned())
                }
                // The message says what happened and what to change.
                DbError::Failed(
                    DbFailure::Timeout { .. }
                    | DbFailure::Interrupted { .. }
                    | DbFailure::UnreadableValue { .. }
                    | DbFailure::Disconnected,
                )
                | DbError::Io { .. } => None,
            });
        }
        let hint = match self {
            Self::ProfileNotFound | Self::ApiNotFound => {
                "run `kurama status` to see the profile, source and API names, or `kurama preset` for the providers to connect; `kurama agent setup` shows how to add another"
            }
            Self::PresetNotFound => "run `kurama preset` to list the presets",
            Self::ConfigInvalid | Self::ArgumentInvalid
                if let Some(preset) = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<PresetError>()) =>
            {
                return Hint::derived(preset.hint().to_owned());
            }
            Self::ConfigInvalid | Self::ArgumentInvalid
                if let Some(input) = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<InputError>()) =>
            {
                return Hint::derived(input.hint().into_owned());
            }
            Self::ArgumentInvalid
                if let Some(reason) = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<NotKept>()) =>
            {
                return Hint::derived(reason.next_step("<profile>"));
            }
            Self::ConfigInvalid => {
                let fix = format!(
                    "fix {} (KURAMA_CONFIG_PATH overrides the location); `kurama agent setup` lists the keys",
                    Self::config_file()
                );
                // Reading one variant's fields, not a choice per variant.
                let elsewhere = error.chain().find_map(|cause| {
                    let Some(CoreError::KeyOfAnotherSection { key, sections, .. }) =
                        cause.downcast_ref()
                    else {
                        return None;
                    };
                    Some(format!(
                        "; this kurama reads `{key}` only in {}, so the key is misplaced or this binary is older than the configuration",
                        sections.join(", ")
                    ))
                });
                return Hint::derived(fix + elsewhere.as_deref().unwrap_or_default());
            }
            Self::MfaTokenUnavailable => {
                let path = Self::config_file();
                let profile = find_executor_error(error)
                    .and_then(ExecutorError::profile_to_log_in)
                    .map_or_else(|| "<profile>".into(), shell_quote);
                return Hint::derived(match choose_store() {
                    Ok(_) => format!(
                        "in a terminal, run `kurama login {profile}` (with [aws.session_cache] off, the command itself), which asks for the code, or set up [onepassword] in {path}"
                    ),
                    Err(reason) => format!(
                        "no MFA session is kept ({reason}): {}, or set up [onepassword] in {path}",
                        reason.next_step(&profile)
                    ),
                });
            }
            Self::MfaProviderFailed => {
                "run `op signin` and check that the 1Password item has a one-time password; for an unattended run export OP_SERVICE_ACCOUNT_TOKEN or set [onepassword] service_account_keychain"
            }
            Self::TerminalRequired => {
                "run `kurama status` to list profiles and `kurama env <profile>` to export one; `kurama audit` lists the recorded calls"
            }
            Self::ExecFailed => {
                "check the command name after `--`; the command inherits PATH from this shell"
            }
            Self::SessionCacheError | Self::TokenStoreError => {
                let failure = error.chain().find_map(find_store_error).cloned();
                return Hint::derived(match (failure, choose_store()) {
                    (Some(StoreError::TooLong(_)), _) => {
                        "ask for fewer scopes, which shortens the token; until then no `kurama login` is needed, as each command gets a token of its own".into()
                    }
                    (Some(StoreError::NotKept(reason)), _) | (_, Err(reason)) => {
                        reason.next_step("<profile>")
                    }
                    (_, Ok(store)) => store.next_step(),
                });
            }
            Self::OAuthLoginRequired => {
                let profile = error
                    .chain()
                    .find_map(|cause| match cause.downcast_ref::<OAuthError>()? {
                        OAuthError::LoginRequired { profile, .. } => Some(profile.as_str()),
                        OAuthError::Rejected(_)
                        | OAuthError::Unavailable(_)
                        | OAuthError::NotRenewed { .. }
                        | OAuthError::ClientRejected { .. }
                        | OAuthError::PastedSecretRejected { .. }
                        | OAuthError::Failed(_)
                        | OAuthError::Config(_)
                        | OAuthError::UnexpectedState(_) => None,
                    })
                    .unwrap_or("<profile>");
                let profile = shell_quote(profile);
                return Hint::derived(match choose_store() {
                    Ok(_) => format!("run `kurama login {profile}` in a terminal"),
                    // This run would not find what a login got.
                    Err(reason) => format!("{reason}; {}", reason.next_step(&profile)),
                });
            }
            Self::SecretUnavailable => {
                "run `op signin`, or export OP_SERVICE_ACCOUNT_TOKEN (or set [onepassword] service_account_keychain) for an unattended run; check the op:// reference, and [onepassword] cli_path where `op` is not on PATH"
            }
            Self::SecretInvalid => {
                "a secret reference is op://<vault>/<item>/<field>, aws-secrets://<aws-profile>/<secret-id>[?region=<region>][#<json-key>] or aws-ssm://<aws-profile>/<parameter-name>[?region=<region>]"
            }
            Self::SecretRejected => {
                // No fallback naming both stores -- a hint that cannot say
                // which one refused is one no assertion can tell from the
                // right one.
                let store = error.chain().find_map(|cause| {
                    match cause.downcast_ref::<SecretError>()?.failure {
                        SecretFailure::Rejected { store, not_found } => Some((store, not_found)),
                        SecretFailure::NeedsAPerson
                        | SecretFailure::Invalid
                        | SecretFailure::Unreachable => None,
                    }
                });
                return Hint::Derived(store.map(|(store, not_found)| {
                    let actions = store.iam_actions();
                    if not_found {
                        format!("check the name in the reference; the role also needs {actions}")
                    } else {
                        format!("the role of the AWS profile in the reference needs {actions}")
                    }
                }));
            }
            Self::SecretFailed => {
                "check the network and the region of the reference; nothing was read, so retrying can work"
            }
            Self::OutputFailed => {
                "make room or send stdout elsewhere; the command had run, so read what it changed before running it again"
            }
            Self::ApiOutputFailed => {
                "name a file in a directory that exists and is writable, not a directory or a read-only file; nothing at the path was changed"
            }
            Self::ApiTargetRequired => {
                "pass a TARGET (/path or operationId), or use --ops; the explorer requires a terminal with TERM other than dumb, in a run that is not an agent's"
            }
            Self::ApiSpecRequired => {
                let api = api_named(error);
                return Hint::derived(format!(
                    "add openapi = \"<URL or file>\" under [api.{api}] in config.toml"
                ));
            }
            Self::ApiSpecUnavailable
                if error.chain().any(|cause| {
                    matches!(
                        cause.downcast_ref::<ApiError>(),
                        Some(ApiError::SpecNeedsCredential { .. })
                    )
                }) =>
            {
                let api = api_named(error);
                return Hint::derived(format!(
                    "run `kurama api {api} --refresh-spec` without --dry-run to cache the description, then dry-run again"
                ));
            }
            Self::ApiSpecUnavailable
                if matches!(
                    error.downcast_ref(),
                    Some(ApiError::OperationUndecided { .. })
                ) =>
            {
                let api = shell_quote(api_named(error));
                return Hint::derived(format!(
                    "run `kurama api {api} --ops --refresh-spec`, which fetches the description with the API's credential and lists its operations, then run this command again with one of them, or give the target as `METHOD /path`"
                ));
            }
            Self::ApiSpecUnavailable => {
                // Reading one variant's fields, not a choice per variant.
                let Some((key, from_url)) = error.chain().find_map(|cause| {
                    let Some(ApiError::SpecUnavailable { key, location, .. }) =
                        cause.downcast_ref::<ApiError>()
                    else {
                        return None;
                    };
                    Some((*key, location.contains("://")))
                }) else {
                    return Hint::Derived(None);
                };
                let api = api_named(error);
                return Hint::derived(match (key, from_url) {
                    (Some(key), true) => format!(
                        "check the {key} URL under [api.{api}]; `kurama api {api} --refresh-spec` fetches it again"
                    ),
                    (Some(key), false) => format!("check the {key} file under [api.{api}]"),
                    (None, true) => "only a file is opened by its path: download the description, or name its URL in openapi under an [api.<name>] of config.toml".to_owned(),
                    (None, false) => "check that the path names a file you can read".to_owned(),
                });
            }
            Self::ApiSpecInvalid => {
                let Some(key) = error.chain().find_map(|cause| {
                    let Some(ApiError::SpecInvalid { key, .. }) = cause.downcast_ref::<ApiError>()
                    else {
                        return None;
                    };
                    Some(*key)
                }) else {
                    return Hint::Derived(None);
                };
                let api = api_named(error);
                return Hint::derived(match key {
                    None => "the file must be OpenAPI 3.0 / 3.1 or Swagger 2.0, as JSON or YAML, or a Google Discovery Document".to_owned(),
                    // A match on the configured key's text, not on a variant.
                    Some(key) => match key {
                        "graphql" | "graphql_schema" => format!(
                            "the graphql schema of [api.{api}] must be a GraphQL introspection result: JSON with a __schema"
                        ),
                        "discovery" => format!(
                            "the discovery document under [api.{api}] must be a Google Discovery Document (discovery#restDescription) as JSON"
                        ),
                        _ => format!(
                            "the openapi document under [api.{api}] must be OpenAPI 3.0 / 3.1 or Swagger 2.0, as JSON or YAML"
                        ),
                    },
                });
            }
            Self::ApiHttpError => {
                let failure = error.downcast_ref::<ApiError>();
                if let Some(ApiError::RequestFailed(HttpError::TooLong { .. })) = failure {
                    return Hint::Fixed(
                        "--max-bytes BYTES raises the limit; if this was a write, find out what it changed before you send it again",
                    );
                }
                if let Some(api) = failure.and_then(ApiError::api).map(shell_quote) {
                    return Hint::derived(format!(
                        "if the path is a guess: `kurama api {api} --ops` lists the ones there are, each added to base_url as it is written"
                    ));
                }
                return Hint::of_answer(error);
            }
            Self::ApiOperationNotFound => {
                let api = shell_quote(api_named(error));
                return Hint::derived(format!(
                    "run `kurama api {api} --ops` to list the operations, `--ops WORD` to search them; a path starts with /"
                ));
            }
            Self::ApiParameterMissing => {
                let api = shell_quote(api_named(error));
                let operation = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<ApiError>()?.operation())
                    .map_or_else(|| "<OP>".into(), shell_quote);
                return Hint::derived(format!(
                    "run `kurama api {api} {operation} --describe` to see the parameters and the body"
                ));
            }
            Self::ConfigWriteFailed => {
                return Hint::Derived(
                    error
                        .chain()
                        .find_map(|cause| cause.downcast_ref::<WriteError>())
                        .map(|error| match error {
                            WriteError::Io { path, .. } => format!(
                                "check that {} and its directory are writable; the file was not changed",
                                path.display()
                            ),
                            WriteError::Changed { path } => format!(
                                "{} was changed by something else after kurama read it; try again to start from the current file",
                                path.display()
                            ),
                            WriteError::Refused { .. } => {
                                "correct that file, then try again".to_owned()
                            }
                        }),
                );
            }
            Self::ApiSigningTargetRequired => {
                let api = api_named(error);
                return Hint::derived(format!(
                    "set the missing SigV4 setting under [api.{api}] in config.toml, or pass its --service / --region option"
                ));
            }
            Self::BrowserFailed => {
                "in a terminal of your own, run the same `kurama console` command with `--no-browser` added and open the URL it prints in a browser; the URL signs in to the console, so keep it out of anything you share"
            }
            Self::ApiIntrospectionRefused => {
                let Some(api) = error
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<ApiError>()?.api())
                else {
                    return Hint::Derived(None);
                };
                return Hint::derived(format!(
                    "save the schema as an introspection result (JSON with __schema) from where introspection is allowed, and set graphql_schema = \"<file>\" under [api.{api}]"
                ));
            }
            Self::AgentInstallFailed => {
                "name a --dir that is a writable directory; the Skills written before this one stay, and a rerun writes only what differs"
            }
            Self::McpListenFailed => {
                "choose another [mcp] listen port, or stop the process holding this one (lsof -nP -iTCP -sTCP:LISTEN)"
            }
            Self::ApiPageUnusable | Self::ApiGraphqlError => return Hint::of_answer(error),
            Self::ApiResponseTooLong => {
                "raise the limit with --max-bytes BYTES, or with max_response_bytes in the [api.*] section; if this answered a write, the write was carried out: do not repeat it"
            }
            Self::ObsidianUnavailable => {
                "start Obsidian and enable Settings > General > Command line interface, or set [obsidian] cli_path to the CLI (/Applications/Obsidian.app/Contents/MacOS/obsidian)"
            }
            Self::ObsidianPathRefused => {
                let Some(refused) = error.chain().find_map(|cause| {
                    cause.downcast_ref::<crate::domain::functions::obsidian::PathRefused>()
                }) else {
                    return Hint::Derived(None);
                };
                return Hint::derived(refused.hint());
            }
            Self::DiagnosisFailed => {
                "check the execution ARN and status in the Step Functions console, and the network"
            }
            Self::DiagnosisThrottled => "wait a minute, then run the same command once more",
            Self::DiagnosisSessionExpired => {
                "run the same command once more, which asks for a new session; when it happens again, check this machine's clock and that the region is enabled for the account"
            }
            Self::DiagnosisDenied => {
                "allow states:DescribeExecution and states:GetExecutionHistory on the executions of the state machine, and kms:Decrypt on its key when it has one, for the role in [agent.step_functions]"
            }
            Self::AgentPolicyDenied => {
                if let Some(denied) = error.downcast_ref::<Denied>() {
                    return Hint::derived(match denied {
                        Denied::NotConfigured => "a person runs `kurama diagnose <ARN>` in a terminal, which offers the section for that state machine, or adds their own with `kurama config add`; `kurama diagnose --sample` shows an answer without it",
                        Denied::Section(_) => "a person corrects it in config.toml, for example with `kurama config set agent.step_functions.KEY VALUE`, or in the AWS files",
                        Denied::Unchecked => "`kurama config check` says why they cannot be read",
                        Denied::Execution => "check the ARN; one state machine is allowed, and `kurama config show agent` says which",
                    }.into());
                }
                // Nobody is asked for `console --no-browser`, and no key allows
                // it: what it prints is for the person themselves.
                let console_url = error.chain().any(|cause| {
                    cause
                        .downcast_ref::<crate::shell::agent_policy::ConsoleUrlDenied>()
                        .is_some()
                });
                if console_url {
                    return Hint::derived(
                        "ask a person to run it themselves in a terminal; `kurama exec` runs a command with the role for an agent".to_owned(),
                    );
                }
                if let Some(denied) = error.chain().find_map(|cause| {
                    cause.downcast_ref::<crate::shell::agent_policy::PastedKeyDenied>()
                }) {
                    return Hint::derived(denied.hint());
                }
                let Some((denied, moved)) = find_policy_refusal(error) else {
                    return Hint::Derived(None);
                };
                return Hint::derived(match moved.filter(|_| denied.answer != Some(Answer::No)) {
                    Some(api) => format!("{}; {}", denied.hint(), refetch_hint(api)),
                    None => denied.hint(),
                });
            }
            Self::AwsCredentialsMissing => match find_lacking_keys(error) {
                Some(Some(remedy)) => {
                    let place = match remedy {
                        Remedy::SignIn { .. } => " in a terminal",
                        Remedy::Configure(_) => "",
                    };
                    return Hint::derived(format!("run `{}`{place}", remedy.command()));
                }
                Some(None) => "correct the AWS settings the message names",
                None => {
                    "run `aws configure` to store access keys or `aws configure sso` to use IAM Identity Center, for this profile or for the one its source_profile names"
                }
            },
            Self::ApiArgumentInvalid => {
                return Hint::Derived(
                    error
                        .chain()
                        .find_map(|cause| cause.downcast_ref::<ApiError>()?.argument_hint()),
                );
            }
            Self::StsAccessDenied
                if matches!(
                    find_executor_error(error),
                    Some(ExecutorError::StsFailed {
                        kind: StsErrorKind::RoleNotAssigned,
                        ..
                    })
                ) =>
            {
                "correct `sso_role_name` and `sso_account_id` in ~/.aws/config, or ask the administrator of your IAM Identity Center to assign the permission set; to see what is assigned, press `a` on the home screen of `kurama` and choose `connect aws`"
            }
            Self::StsAccessDenied => {
                "the trust policy of a role says who may assume it, and can ask for MFA and an external ID: compare it with the profile in ~/.aws/config"
            }
            Self::OAuthRejected
                if let Some(OAuthError::Unavailable(_)) = find_oauth_error(error) =>
            {
                "try again later"
            }
            Self::OAuthRejected
                if let Some(OAuthError::NotRenewed { profile, .. }) = find_oauth_error(error) =>
            {
                return Hint::derived(format!(
                    "run `kurama login {} --force` in a terminal",
                    shell_quote(profile)
                ));
            }
            Self::OAuthRejected
                if let Some(OAuthError::ClientRejected { profile, .. }) =
                    find_oauth_error(error) =>
            {
                return Hint::derived(format!(
                    "check `client_id` and `client_secret` of [auth.{profile}] in config.toml"
                ));
            }
            // The message already says what to do: the remote side's answer,
            // the argument that was wrong, or the STS refusal as AWS named it.
            Self::ProfileInvalid
            | Self::KindUnsupported
            | Self::StsInvalidMfaToken
            | Self::StsInvalidCredentials
            | Self::StsRoleNotFound
            | Self::StsMfaRequired
            | Self::StsServiceError
            | Self::FederationFailed
            | Self::OAuthRejected
            | Self::OAuthFailed
            | Self::ArgumentInvalid
            | Self::ApiRequestFailed
            | Self::JqError
            | Self::ObsidianFailed => return Hint::None,
            // A `data`, `db` or `s3` failure got its hint from the typed error
            // above; reaching here means that error has none.
            Self::DataInvalid
            | Self::DataFailed
            | Self::DataRejected
            | Self::DbInvalid
            | Self::DbUnreachable
            | Self::DbFailed
            | Self::DbRejected
            | Self::S3Invalid
            | Self::S3Rejected
            | Self::S3Failed => return Hint::None,
            // A bug: nothing a person can do differs from what the message says.
            Self::Internal => return Hint::None,
        };
        Hint::Fixed(hint)
    }

    /// Walk the error chain and pick the code of the first typed error.
    pub fn classify(error: &anyhow::Error) -> Self {
        for cause in error.chain() {
            if cause.downcast_ref::<S3Invalid>().is_some() {
                return Self::S3Invalid;
            }
            if cause.downcast_ref::<JqFailed>().is_some() {
                return Self::JqError;
            }
            if cause.downcast_ref::<OutputFailed>().is_some() {
                return Self::OutputFailed;
            }
            if let Some(error) = cause.downcast_ref::<S3Error>() {
                return match error {
                    S3Error::Invalid(_) => Self::S3Invalid,
                    S3Error::Rejected(_)
                    | S3Error::ReadRejected(_)
                    | S3Error::Changed
                    | S3Error::Redirected { .. } => Self::S3Rejected,
                    S3Error::Failed => Self::S3Failed,
                };
            }
            if let Some(error) = cause.downcast_ref::<DbError>() {
                return match error {
                    DbError::Invalid(_) => Self::DbInvalid,
                    DbError::Unreachable(_)
                    | DbError::TunnelUnavailable(_)
                    | DbError::CertificateName(_) => Self::DbUnreachable,
                    DbError::Rejected(_) => Self::DbRejected,
                    DbError::Failed(_) | DbError::Io { .. } => Self::DbFailed,
                };
            }
            if let Some(error) = cause.downcast_ref::<DataError>() {
                return match error {
                    DataError::Invalid(_) | DataError::Sql(_) => Self::DataInvalid,
                    DataError::S3Rejected(_)
                    | DataError::S3OtherRegion { .. }
                    | DataError::S3Redirected { .. } => Self::DataRejected,
                    DataError::Sqlite {
                        source: DbError::Invalid(_),
                        ..
                    } => Self::DataInvalid,
                    DataError::Sqlite { .. }
                    | DataError::Engine(_)
                    | DataError::Refused(_)
                    | DataError::BrokenRow
                    | DataError::LeadingLines { .. }
                    | DataError::Timeout(_)
                    | DataError::Interrupted(_)
                    | DataError::Incomplete
                    | DataError::S3Failed
                    | DataError::Changed
                    | DataError::Io(_)
                    | DataError::InputIo { .. } => Self::DataFailed,
                };
            }
            if let Some(error) = cause.downcast_ref::<CliExecutorError>() {
                return match error {
                    CliExecutorError::ProfileNotFound(_) => Self::ProfileNotFound,
                    CliExecutorError::TerminalRequired => Self::TerminalRequired,
                    CliExecutorError::ExecFailed { .. } => Self::ExecFailed,
                    CliExecutorError::KindUnsupported { .. } => Self::KindUnsupported,
                    // An effect that needs the credentials ran before the
                    // workflow produced them: its own invariant, so a bug.
                    CliExecutorError::CredentialsNotAvailable(_) => Self::Internal,
                };
            }
            if let Some(error) = cause.downcast_ref::<OAuthError>() {
                return match error {
                    OAuthError::LoginRequired { .. } => Self::OAuthLoginRequired,
                    OAuthError::Rejected(_)
                    | OAuthError::Unavailable(_)
                    | OAuthError::NotRenewed { .. }
                    | OAuthError::ClientRejected { .. }
                    | OAuthError::PastedSecretRejected { .. } => Self::OAuthRejected,
                    OAuthError::Failed(_) => Self::OAuthFailed,
                    OAuthError::Config(_) => Self::ConfigInvalid,
                    OAuthError::UnexpectedState(_) => Self::Internal,
                };
            }
            if cause
                .downcast_ref::<crate::shell::cli::commands::agent_install::SkillWriteFailed>()
                .is_some()
            {
                return Self::AgentInstallFailed;
            }
            if cause
                .downcast_ref::<crate::shell::cli::commands::mcp::McpListenFailed>()
                .is_some()
            {
                return Self::McpListenFailed;
            }
            if cause
                .downcast_ref::<crate::domain::functions::obsidian::PathRefused>()
                .is_some()
            {
                return Self::ObsidianPathRefused;
            }
            if let Some(error) =
                cause.downcast_ref::<crate::adapters::obsidian_cli::ObsidianCliError>()
            {
                use crate::adapters::obsidian_cli::ObsidianCliError;
                return match error {
                    ObsidianCliError::NotRunnable { .. }
                    | ObsidianCliError::NoAnswer { .. }
                    | ObsidianCliError::NotConnected { .. } => Self::ObsidianUnavailable,
                    ObsidianCliError::Failed { .. } | ObsidianCliError::NotJson { .. } => {
                        Self::ObsidianFailed
                    }
                };
            }
            if let Some(error) = cause.downcast_ref::<ApiError>() {
                return match error {
                    ApiError::NotFound(_) => Self::ApiNotFound,
                    ApiError::TargetRequired => Self::ApiTargetRequired,
                    ApiError::ArgumentInvalid(_)
                    | ApiError::BoundaryRequired { .. }
                    | ApiError::BaseUrlRequired
                    | ApiError::SectionRequired => Self::ApiArgumentInvalid,
                    ApiError::HttpStatus { .. } => Self::ApiHttpError,
                    ApiError::RequestFailed(HttpError::TooLong { status, .. }) => match status {
                        200..300 => Self::ApiResponseTooLong,
                        _ => Self::ApiHttpError,
                    },
                    ApiError::RequestFailed(_) => Self::ApiRequestFailed,
                    ApiError::PageUnusable { .. } => Self::ApiPageUnusable,
                    ApiError::PagesTooLong { .. } => Self::ApiResponseTooLong,
                    ApiError::OutputFailed { .. } => Self::ApiOutputFailed,
                    ApiError::SigningTargetRequired { .. } => Self::ApiSigningTargetRequired,
                    ApiError::SpecRequired { .. } => Self::ApiSpecRequired,
                    ApiError::SpecUnavailable { .. }
                    | ApiError::SpecNeedsCredential { .. }
                    | ApiError::OperationUndecided { .. } => Self::ApiSpecUnavailable,
                    ApiError::CachedOperationDenied { .. } => Self::AgentPolicyDenied,
                    ApiError::SpecInvalid { .. } => Self::ApiSpecInvalid,
                    ApiError::OperationNotFound { .. } => Self::ApiOperationNotFound,
                    ApiError::OperationInput {
                        error: OperationRequestError::Missing { .. },
                        ..
                    } => Self::ApiParameterMissing,
                    ApiError::OperationInput { .. } => Self::ApiArgumentInvalid,
                    ApiError::IntrospectionRefused { .. } => Self::ApiIntrospectionRefused,
                    ApiError::GraphQl { .. } => Self::ApiGraphqlError,
                };
            }
            if let Some(error) = cause.downcast_ref::<SecretError>() {
                // The AssumeRole path classified itself already: a missing
                // login is exit 3 and a refused role is exit 4, and this reference
                // is malformed in neither case. A chain that classifies as
                // nothing says nothing, so the resolver's own failure still
                // decides rather than `INTERNAL`.
                return error
                    .cause
                    .as_ref()
                    .map(|cause| Self::classify(cause))
                    .filter(|code| *code != Self::Internal)
                    .unwrap_or_else(|| Self::from_secret_failure(error.failure));
            }
            if cause.downcast_ref::<PastedKeyError>().is_some() {
                return Self::SecretUnavailable;
            }
            if cause.downcast_ref::<TokenStoreError>().is_some() {
                return Self::TokenStoreError;
            }
            if let Some(error) = cause.downcast_ref::<ExecutorError>() {
                return match error {
                    ExecutorError::MfaRequired { .. } => Self::MfaTokenUnavailable,
                    ExecutorError::SessionDenied { .. } => Self::StsAccessDenied,
                    ExecutorError::MfaFailed(_) => Self::MfaProviderFailed,
                    ExecutorError::InvalidProfile(_) => Self::ProfileInvalid,
                    ExecutorError::StsFailed { kind, .. } => Self::from_sts_kind(kind),
                    ExecutorError::UnexpectedState(_) => Self::Internal,
                };
            }
            if cause.downcast_ref::<SessionCacheError>().is_some() {
                return Self::SessionCacheError;
            }
            if cause.downcast_ref::<FederationError>().is_some() {
                return Self::FederationFailed;
            }
            if cause.downcast_ref::<WriteError>().is_some() {
                return Self::ConfigWriteFailed;
            }
            // On its own only from `refuse_an_unknown_name`; what keeps
            // nothing is a `StoreError`.
            if cause.downcast_ref::<NotKept>().is_some() {
                return Self::ArgumentInvalid;
            }
            if cause.downcast_ref::<InputError>().is_some() {
                return Self::ConfigInvalid;
            }
            if let Some(error) = cause.downcast_ref::<PresetError>() {
                return match error {
                    PresetError::NotFound(_) => Self::PresetNotFound,
                    PresetError::UnknownInput { .. }
                    | PresetError::MissingInputs { .. }
                    | PresetError::LiteralSecret { .. }
                    | PresetError::InputRefused { .. }
                    | PresetError::ApiTaken { .. }
                    | PresetError::AuthIncompatible { .. } => Self::ArgumentInvalid,
                };
            }
            if cause.downcast_ref::<toml::de::Error>().is_some() {
                return Self::ConfigInvalid;
            }
            if let Some(error) = cause.downcast_ref::<CoreError>() {
                match error {
                    CoreError::Configuration(_)
                    | CoreError::TomlParse(_)
                    | CoreError::KeyOfAnotherSection { .. }
                    | CoreError::AuthNamedLikeAwsProfile(_) => return Self::ConfigInvalid,
                    // Untyped failures (a terminal, the home directory, an SDK
                    // call reduced to text): the chain below may still name
                    // what happened, so the walk goes on and ends `INTERNAL`.
                    CoreError::Internal(_)
                    | CoreError::Other(_)
                    | CoreError::Io(_)
                    | CoreError::JsonParse(_)
                    | CoreError::AwsSdk(_) => {}
                }
            }
            if cause.downcast_ref::<BrowserError>().is_some() {
                return Self::BrowserFailed;
            }
            if cause
                .downcast_ref::<crate::shell::agent_policy::AgentPolicyDenied>()
                .is_some()
                || cause
                    .downcast_ref::<crate::shell::agent_policy::ConsoleUrlDenied>()
                    .is_some()
                || cause
                    .downcast_ref::<crate::shell::agent_policy::PastedKeyDenied>()
                    .is_some()
            {
                return Self::AgentPolicyDenied;
            }
        }
        if error.is::<Denied>() {
            return Self::AgentPolicyDenied;
        }
        if let Some(role) = error.downcast_ref::<RoleUnavailable>() {
            return Self::from_sts_kind(&role.kind);
        }
        if let Some(failed) = error.downcast_ref() {
            use crate::domain::functions::step_functions::ReadFailed;
            return match failed {
                ReadFailed::Throttled => Self::DiagnosisThrottled,
                ReadFailed::Expired => Self::DiagnosisSessionExpired,
                ReadFailed::Denied => Self::DiagnosisDenied,
                ReadFailed::Unverified => Self::DiagnosisFailed,
            };
        }
        Self::Internal
    }

    /// What the store said happened, as one code.
    fn from_secret_failure(failure: SecretFailure) -> Self {
        match failure {
            SecretFailure::NeedsAPerson => Self::SecretUnavailable,
            SecretFailure::Invalid => Self::SecretInvalid,
            SecretFailure::Rejected { .. } => Self::SecretRejected,
            SecretFailure::Unreachable => Self::SecretFailed,
        }
    }

    fn from_sts_kind(kind: &StsErrorKind) -> Self {
        match kind {
            StsErrorKind::AccessDenied | StsErrorKind::RoleNotAssigned => Self::StsAccessDenied,
            StsErrorKind::InvalidMfaToken => Self::StsInvalidMfaToken,
            StsErrorKind::InvalidCredentials => Self::StsInvalidCredentials,
            StsErrorKind::RoleNotFound => Self::StsRoleNotFound,
            StsErrorKind::MfaRequired => Self::StsMfaRequired,
            StsErrorKind::ServiceError => Self::StsServiceError,
            StsErrorKind::CredentialsMissing | StsErrorKind::KeysLacking { .. } => {
                Self::AwsCredentialsMissing
            }
            StsErrorKind::KeysUnreadable => Self::SecretUnavailable,
        }
    }

    /// A JSON client keeps stderr to one error document, including usage
    /// errors; `hint` is the subcommand's own, when it has one.
    pub fn json_error(self, message: &str, hint: Option<String>) -> serde_json::Value {
        super::client_error::document(self, message, hint, None, None, None, None)
    }

    /// Include the same typed cause chain and actionable hint as text errors,
    /// what the run was doing when a wait ended, and the correction a wrong
    /// SELECT needs.
    pub fn json_error_with_context(self, error: &anyhow::Error) -> serde_json::Value {
        let data = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<DataError>());
        let database = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<DbError>());
        super::client_error::document(
            self,
            &format!("{error:#}"),
            self.hint(error),
            data,
            database,
            find_oauth_error(error),
            find_policy_refusal(error).and_then(|(denied, _)| denied.answer),
        )
    }

    /// Describe clap usage failures without echoing SQL or URL credentials.
    pub fn usage_message(error: &clap::Error, subcommand: &str) -> String {
        super::client_error::usage_message(error, subcommand)
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The refusal of a call that a person can let through, and the API whose
/// operation may have moved since the copy of the description it was read from.
fn find_policy_refusal(error: &anyhow::Error) -> Option<(&AgentPolicyDenied, Option<&str>)> {
    if let Some(ApiError::CachedOperationDenied { api, denied }) = error.downcast_ref() {
        return Some((denied, Some(api)));
    }
    let denied = error.chain().find_map(|cause| cause.downcast_ref())?;
    Some((denied, None))
}

/// For what an old copy of the description of `api` decided.
fn refetch_hint(api: &str) -> String {
    format!(
        "an operation that has changed since its description was cached needs `kurama api {} --ops --refresh-spec` first, which an agent may run",
        shell_quote(api)
    )
}

/// The `[api.*]` section or the description file a failure of `kurama api`
/// is about, for a hint that names it.
fn api_named(error: &anyhow::Error) -> &str {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ApiError>()?.api())
        .unwrap_or("<name>")
}

/// Why the credential store failed, for sessions or for tokens.
fn find_store_error<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a StoreError> {
    if let Some(SessionCacheError(error)) = cause.downcast_ref() {
        return Some(error);
    }
    let TokenStoreError(error) = cause.downcast_ref()?;
    Some(error)
}

/// Why a profile got no credentials. A secret read with its role keeps that
/// failure apart from the chain.
fn find_executor_error(error: &anyhow::Error) -> Option<&ExecutorError> {
    error
        .chain()
        .find_map(|cause| match cause.downcast_ref::<SecretError>() {
            Some(secret) => find_executor_error(secret.cause.as_deref()?),
            None => cause.downcast_ref(),
        })
}

/// Whether the settings or the login of a profile give no keys and, within,
/// what changes it.
fn find_lacking_keys(error: &anyhow::Error) -> Option<Option<&Remedy>> {
    let ExecutorError::StsFailed {
        kind: StsErrorKind::KeysLacking { remedy },
        ..
    } = find_executor_error(error)?
    else {
        return None;
    };
    Some(remedy.as_ref())
}

fn find_oauth_error(error: &anyhow::Error) -> Option<&OAuthError> {
    error.chain().find_map(|cause| cause.downcast_ref())
}

/// The pasted key that a provider refused.
fn find_refused_key<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a RefusedKey> {
    if let Some(OAuthError::PastedSecretRejected { key, .. }) = cause.downcast_ref() {
        return Some(key);
    }
    cause.downcast_ref::<ApiError>()?.refused_key()
}

/// A pasted key that is not at hand, on its own or as the reason a reference
/// could not be read.
fn find_pasted_key_error<'a>(
    cause: &'a (dyn std::error::Error + 'static),
) -> Option<&'a PastedKeyError> {
    cause
        .downcast_ref()
        .or_else(|| cause.downcast_ref::<SecretError>()?.as_pasted_key())
}

/// What to do about a `kurama s3` failure; each variant has one fixed text.
fn s3_hint(cause: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    if let Some(invalid) = cause.downcast_ref::<S3Invalid>() {
        return Some(invalid.hint());
    }
    Some(match cause.downcast_ref::<S3Error>()? {
        S3Error::Invalid(invalid) => invalid.hint(),
        S3Error::Rejected(_) => {
            "check the bucket name and that the AWS profile's role may list it: s3:ListBucket on the bucket, s3:ListAllMyBuckets for --buckets"
        }
        S3Error::ReadRejected(_) => {
            "check the key and that the AWS profile's role may read it: s3:GetObject on the object (without s3:ListBucket a missing key reads as AccessDenied)"
        }
        S3Error::Changed => {
            "run --head for the current ETag, or drop --if-match to read the object as it is now"
        }
        S3Error::Redirected { .. } => {
            "pass --region with the bucket's region; `aws s3api head-bucket` reports it as BucketRegion"
        }
        S3Error::Failed => {
            "check the network; raise request_timeout_secs in the [s3.*] when S3 answers slowly"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn data_error_causes_appear_once_in_text_and_json() {
        use crate::domain::types::dataset::{DataError, InvalidInput};
        use crate::ports::HttpError;

        for (error, code, message, hint) in [
            (
                anyhow::Error::from(DataError::Invalid(InvalidInput::TableRequired)),
                ErrorCode::DataInvalid,
                "name one table; --tables lists what there is",
                Some("run the same data input with --tables, then choose a listed table"),
            ),
            (
                anyhow::Error::from(DataError::Invalid(InvalidInput::RequestFile {
                    path: "query.sql".into(),
                    source: std::io::Error::other("file unreadable"),
                })),
                ErrorCode::DataInvalid,
                "cannot read data request or SQL file query.sql: file unreadable",
                Some("check the --request or --file path and its read permissions"),
            ),
            (
                anyhow::Error::from(DataError::Io(std::io::Error::other("disk failure"))),
                ErrorCode::DataFailed,
                "data file operation failed: disk failure",
                None,
            ),
            (
                anyhow::Error::from(ApiError::RequestFailed(HttpError::Timeout { seconds: 1 })),
                ErrorCode::ApiRequestFailed,
                "request failed: request timed out after 1s",
                None,
            ),
        ] {
            let error = error.context("operation context");
            let expected = format!("operation context: {message}");
            assert_eq!(ErrorCode::classify(&error), code);
            assert_eq!(format!("{error:#}"), expected);
            let document = code.json_error_with_context(&error);
            assert_eq!(document["error"]["message"], expected);
            assert_eq!(document["error"]["exit_code"], code.exit_code());
            assert_eq!(code.hint(&error).as_deref(), hint);
            assert_eq!(
                document["error"]["hint"],
                serde_json::to_value(hint).unwrap()
            );
        }
    }

    #[test]
    fn classifies_typed_errors_through_anyhow_context() {
        let error: anyhow::Error = Err::<(), _>(CliExecutorError::ProfileNotFound("x".into()))
            .context("outer")
            .unwrap_err();
        assert_eq!(ErrorCode::classify(&error), ErrorCode::ProfileNotFound);
        assert_eq!(ErrorCode::ProfileNotFound.exit_code(), 2);

        let error: anyhow::Error = Err::<(), _>(ExecutorError::StsFailed {
            kind: StsErrorKind::AccessDenied,
            message: "denied".into(),
        })
        .context("AssumeRole workflow failed")
        .unwrap_err();
        assert_eq!(ErrorCode::classify(&error), ErrorCode::StsAccessDenied);
        assert_eq!(ErrorCode::StsAccessDenied.exit_code(), 4);

        let error: anyhow::Error = ExecutorError::MfaRequired {
            serial: "arn".into(),
            profile: "my ops".into(),
        }
        .into();
        assert_eq!(ErrorCode::classify(&error), ErrorCode::MfaTokenUnavailable);
        let hint = ErrorCode::MfaTokenUnavailable.hint(&error).unwrap();
        assert!(hint.contains("`kurama login 'my ops'`"), "{hint}");
    }

    /// The AssumeRole path classifies itself. Reporting a refused role or a
    /// wrong TOTP as `SECRET_INVALID` tells a person their reference is
    /// malformed and an agent that exit 2 cannot be retried, and both are
    /// wrong.
    #[test]
    fn a_reference_whose_role_cannot_be_assumed_keeps_the_code_of_what_failed() {
        let refused: anyhow::Error = ExecutorError::StsFailed {
            kind: StsErrorKind::AccessDenied,
            message: "not authorized to perform sts:AssumeRole".into(),
        }
        .into();
        let error: anyhow::Error = SecretError::unclassified(
            SecretFailure::Unreachable,
            "aws-secrets://dev/app/db#password: the role of the AWS profile dev \
             could not be assumed",
            refused,
        )
        .into();
        assert_eq!(ErrorCode::classify(&error), ErrorCode::StsAccessDenied);

        // Its hint has the profile of the reference too.
        let waiting = ExecutorError::MfaRequired {
            serial: "arn".into(),
            profile: "my ops".into(),
        };
        let error: anyhow::Error =
            SecretError::unclassified(SecretFailure::Unreachable, "aws-ssm://", waiting.into())
                .into();
        let hint = ErrorCode::MfaTokenUnavailable.hint(&error).unwrap();
        assert!(hint.contains("`kurama login 'my ops'`"), "{hint}");

        // A failure the chain classifies as nothing still has a code of its
        // own, and it is the one that says nothing was read.
        let opaque: anyhow::Error = SecretError::unclassified(
            SecretFailure::Unreachable,
            "dev could not be assumed",
            anyhow::anyhow!("socket"),
        )
        .into();
        assert_eq!(ErrorCode::classify(&opaque), ErrorCode::SecretFailed);
        assert_eq!(ErrorCode::SecretFailed.exit_code(), 1);
    }

    /// The hint names the store that refused, and names none when it cannot
    /// tell. A fallback listing every action kurama knows reads like an answer
    /// and is one no assertion can tell from the real one.
    #[test]
    fn the_refusal_hint_names_the_store_and_invents_none() {
        use crate::domain::types::AwsSecretStore;

        let db: anyhow::Error = SecretError::rejected(
            AwsSecretStore::SecretsManager,
            false,
            "GetSecretValue AccessDeniedException",
        )
        .into();
        assert_eq!(
            ErrorCode::SecretRejected.hint(&db).as_deref(),
            Some(
                "the role of the AWS profile in the reference needs \
                 secretsmanager:GetSecretValue, and kms:Decrypt when the secret uses a \
                 customer-managed key"
            )
        );

        let source: anyhow::Error = SecretError::rejected(
            AwsSecretStore::ParameterStore,
            false,
            "GetParameter AccessDeniedException",
        )
        .into();
        assert_eq!(
            ErrorCode::SecretRejected.hint(&source).as_deref(),
            Some(
                "the role of the AWS profile in the reference needs ssm:GetParameter, \
                 and kms:Decrypt for a SecureString"
            )
        );

        // A store that says the name does not exist points at the name first,
        // and still names the permission.
        let missing: anyhow::Error = SecretError::rejected(
            AwsSecretStore::ParameterStore,
            true,
            "GetParameter ParameterNotFound",
        )
        .into();
        assert_eq!(
            ErrorCode::SecretRejected.hint(&missing).as_deref(),
            Some(
                "check the name in the reference; the role also needs ssm:GetParameter, \
                 and kms:Decrypt for a SecureString"
            )
        );

        let unknown: anyhow::Error = anyhow::anyhow!("something else refused");
        assert_eq!(ErrorCode::SecretRejected.hint(&unknown), None);
    }

    /// To unlock the store or to log in again would end the same way.
    #[test]
    fn a_token_too_long_to_keep_is_not_one_to_retry() {
        let error = anyhow::Error::new(TokenStoreError(StoreError::TooLong(8192)))
            .context("the token for 'big' was issued but could not be stored");
        let code = ErrorCode::classify(&error);
        assert_eq!(code, ErrorCode::TokenStoreError);
        let hint = code.hint(&error).unwrap();
        assert!(
            hint.contains("fewer scopes") && !hint.contains("retry"),
            "{hint}"
        );
    }

    #[test]
    fn oauth_and_api_errors_map_to_their_codes_and_the_login_hint_names_the_profile() {
        let error: anyhow::Error = Err::<(), _>(OAuthError::LoginRequired {
            profile: "github".into(),
            message: "no token".into(),
        })
        .context("Failed to get a token for 'github'")
        .unwrap_err();
        assert_eq!(ErrorCode::classify(&error), ErrorCode::OAuthLoginRequired);
        assert_eq!(ErrorCode::OAuthLoginRequired.exit_code(), 3);
        assert_eq!(
            ErrorCode::OAuthLoginRequired.hint(&error).as_deref(),
            Some("run `kurama login github` in a terminal")
        );
        for (error, code, exit) in [
            (
                anyhow::Error::from(OAuthError::Rejected("access_denied".into())),
                ErrorCode::OAuthRejected,
                4,
            ),
            (
                OAuthError::Failed("timeout".into()).into(),
                ErrorCode::OAuthFailed,
                1,
            ),
            (
                SecretError::needs_a_person("op").into(),
                ErrorCode::SecretUnavailable,
                3,
            ),
            (
                SecretError::invalid("aws-ssm://dev/app: no such key").into(),
                ErrorCode::SecretInvalid,
                2,
            ),
            (
                SecretError::rejected(
                    crate::domain::types::AwsSecretStore::SecretsManager,
                    false,
                    "GetSecretValue AccessDeniedException",
                )
                .into(),
                ErrorCode::SecretRejected,
                4,
            ),
            (
                SecretError::unreachable("GetParameter: dispatch failure").into(),
                ErrorCode::SecretFailed,
                1,
            ),
            (
                TokenStoreError(StoreError::Backend("locked".into())).into(),
                ErrorCode::TokenStoreError,
                3,
            ),
            (
                ApiError::NotFound("x".into()).into(),
                ErrorCode::ApiNotFound,
                2,
            ),
            (
                ApiError::TargetRequired.into(),
                ErrorCode::ApiTargetRequired,
                2,
            ),
            (
                ApiError::HttpStatus {
                    status: 404,
                    reason: "Not Found".into(),
                    refused_key: None,
                    described: None,
                    unprinted: None,
                }
                .into(),
                ErrorCode::ApiHttpError,
                4,
            ),
            (
                ApiError::GraphQl { unprinted: None }.into(),
                ErrorCode::ApiGraphqlError,
                4,
            ),
            (
                crate::shell::cli::commands::agent_install::SkillWriteFailed {
                    path: "/x/kurama/SKILL.md".into(),
                    source: std::io::ErrorKind::PermissionDenied.into(),
                }
                .into(),
                ErrorCode::AgentInstallFailed,
                1,
            ),
            (
                crate::shell::cli::commands::mcp::McpListenFailed {
                    address: "127.0.0.1:8807".parse().unwrap(),
                    source: std::io::ErrorKind::AddrInUse.into(),
                }
                .into(),
                ErrorCode::McpListenFailed,
                1,
            ),
            (
                crate::domain::functions::obsidian::PathRefused::Outside {
                    path: "Private/a.md".into(),
                    allowed: vec!["Wiki/".into()],
                }
                .into(),
                ErrorCode::ObsidianPathRefused,
                2,
            ),
            (
                crate::adapters::obsidian_cli::ObsidianCliError::NoAnswer { seconds: 20 }.into(),
                ErrorCode::ObsidianUnavailable,
                3,
            ),
            (
                crate::adapters::obsidian_cli::ObsidianCliError::Failed {
                    message: "Vault not found.".into(),
                }
                .into(),
                ErrorCode::ObsidianFailed,
                1,
            ),
            (JqFailed("bad".into()).into(), ErrorCode::JqError, 1),
            (
                OutputFailed(std::io::ErrorKind::StorageFull.into()).into(),
                ErrorCode::OutputFailed,
                1,
            ),
            (
                ApiError::OutputFailed {
                    path: "/x/body.json".into(),
                    status: None,
                    source: std::io::ErrorKind::PermissionDenied.into(),
                }
                .into(),
                ErrorCode::ApiOutputFailed,
                1,
            ),
            (
                ApiError::SigningTargetRequired {
                    api: "apigw".into(),
                    message: "no".into(),
                }
                .into(),
                ErrorCode::ApiSigningTargetRequired,
                2,
            ),
            (
                CliExecutorError::KindUnsupported {
                    name: "github".into(),
                    kind: "oauth",
                    verb: "console",
                }
                .into(),
                ErrorCode::KindUnsupported,
                2,
            ),
            (
                ApiError::SpecRequired {
                    api: "gh".into(),
                    needed: "--ops".into(),
                }
                .into(),
                ErrorCode::ApiSpecRequired,
                2,
            ),
            (
                ApiError::SpecUnavailable {
                    api: "gh".into(),
                    key: Some("openapi"),
                    location: "https://x".into(),
                    message: "refused".into(),
                    refused_key: None,
                }
                .into(),
                ErrorCode::ApiSpecUnavailable,
                1,
            ),
            (
                ApiError::SpecInvalid {
                    api: "gh".into(),
                    key: Some("openapi"),
                    location: "https://x".into(),
                    message: "no paths".into(),
                }
                .into(),
                ErrorCode::ApiSpecInvalid,
                2,
            ),
            (
                ApiError::OperationNotFound {
                    api: "gh".into(),
                    target: "issues/lst".into(),
                    candidates: vec![],
                }
                .into(),
                ErrorCode::ApiOperationNotFound,
                2,
            ),
            (
                ApiError::OperationInput {
                    api: "gh".into(),
                    base_url: None,
                    error: OperationRequestError::Missing {
                        operation: "issues/create".into(),
                        missing: vec!["-P owner=<value>".into()],
                    },
                }
                .into(),
                ErrorCode::ApiParameterMissing,
                2,
            ),
            (
                ApiError::OperationInput {
                    api: "gh".into(),
                    base_url: None,
                    error: OperationRequestError::UnknownParameter {
                        name: "x".into(),
                        known: vec![],
                    },
                }
                .into(),
                ErrorCode::ApiArgumentInvalid,
                2,
            ),
            (
                ApiError::BoundaryRequired {
                    media_type: "multipart/form-data".into(),
                }
                .into(),
                ErrorCode::ApiArgumentInvalid,
                2,
            ),
            (
                ApiError::BaseUrlRequired.into(),
                ErrorCode::ApiArgumentInvalid,
                2,
            ),
            (
                ApiError::SectionRequired.into(),
                ErrorCode::ApiArgumentInvalid,
                2,
            ),
        ] {
            assert_eq!(ErrorCode::classify(&error), code, "{error}");
            assert_eq!(code.exit_code(), exit, "{code}");
        }
    }

    #[test]
    fn the_signing_target_hint_names_the_api_section() {
        let error: anyhow::Error = ApiError::SigningTargetRequired {
            api: "apigw".into(),
            message: "the SigV4 service and region to sign for cannot be told from host \"api.example.com\"".into(),
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSigningTargetRequired.hint(&error).as_deref(),
            Some(
                "set the missing SigV4 setting under [api.apigw] in config.toml, or pass its --service / --region option"
            )
        );
    }

    #[test]
    fn spec_and_operation_hints_name_the_api() {
        let error: anyhow::Error = ApiError::OperationNotFound {
            api: "github".into(),
            target: "issues/lst".into(),
            candidates: vec!["issues/list".into(), "issues/list-for-repo".into()],
        }
        .into();
        assert_eq!(
            error.to_string(),
            "operation \"issues/lst\" is not in the API description; did you mean issues/list, issues/list-for-repo?"
        );
        assert_eq!(
            ErrorCode::ApiOperationNotFound.hint(&error).as_deref(),
            Some(
                "run `kurama api github --ops` to list the operations, `--ops WORD` to search them; a path starts with /"
            )
        );
        let error: anyhow::Error = ApiError::SpecRequired {
            api: "github".into(),
            needed: "--ops".into(),
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSpecRequired.hint(&error).as_deref(),
            Some("add openapi = \"<URL or file>\" under [api.github] in config.toml")
        );
        let error: anyhow::Error = ApiError::OperationInput {
            api: "github".into(),
            base_url: None,
            error: OperationRequestError::Missing {
                operation: "issues/create".into(),
                missing: vec!["-P owner=<value>".into()],
            },
        }
        .into();
        assert_eq!(
            ErrorCode::ApiParameterMissing.hint(&error).as_deref(),
            Some(
                "run `kurama api github issues/create --describe` to see the parameters and the body"
            )
        );
        let from_file: anyhow::Error = ApiError::SpecUnavailable {
            api: "internal".into(),
            key: Some("openapi"),
            location: "/home/me/specs/x.yaml".into(),
            message: "No such file".into(),
            refused_key: None,
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSpecUnavailable.hint(&from_file).as_deref(),
            Some("check the openapi file under [api.internal]")
        );
        let from_url: anyhow::Error = ApiError::SpecUnavailable {
            api: "gh".into(),
            key: Some("openapi"),
            location: "https://x/openapi.json".into(),
            message: "refused".into(),
            refused_key: None,
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSpecUnavailable.hint(&from_url).as_deref(),
            Some(
                "check the openapi URL under [api.gh]; `kurama api gh --refresh-spec` fetches it again"
            )
        );
        // The hints name the key the description is configured under.
        let discovery: anyhow::Error = ApiError::SpecUnavailable {
            api: "sheets".into(),
            key: Some("discovery"),
            location: "/home/me/sheets.json".into(),
            message: "No such file".into(),
            refused_key: None,
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSpecUnavailable.hint(&discovery).as_deref(),
            Some("check the discovery file under [api.sheets]")
        );
        let discovery: anyhow::Error = ApiError::SpecInvalid {
            api: "sheets".into(),
            key: Some("discovery"),
            location: "/home/me/sheets.json".into(),
            message: "not a Google Discovery Document".into(),
        }
        .into();
        assert_eq!(
            ErrorCode::ApiSpecInvalid.hint(&discovery).as_deref(),
            Some(
                "the discovery document under [api.sheets] must be a Google Discovery Document (discovery#restDescription) as JSON"
            )
        );
    }

    #[test]
    fn the_hints_of_a_description_file_name_its_path_and_no_section() {
        let hint = |error: ApiError| {
            let error: anyhow::Error = error.into();
            ErrorCode::classify(&error).hint(&error).unwrap_or_default()
        };
        let unavailable = |location: &str| {
            hint(ApiError::SpecUnavailable {
                api: location.into(),
                key: None,
                location: location.into(),
                message: "No such file".into(),
                refused_key: None,
            })
        };
        assert_eq!(
            unavailable("./http.yaml"),
            "check that the path names a file you can read"
        );
        assert!(unavailable("https://x/openapi.json").starts_with("only a file is opened"));
        assert_eq!(
            hint(ApiError::OperationNotFound {
                api: "./my api.yaml".into(),
                target: "x".into(),
                candidates: vec![],
            }),
            "run `kurama api './my api.yaml' --ops` to list the operations, `--ops WORD` to search them; a path starts with /"
        );
        assert!(hint(ApiError::BaseUrlRequired).contains("--base-url URL"));
        assert!(hint(ApiError::SectionRequired).contains("a person adds one"));
        assert_eq!(hint(ApiError::ArgumentInvalid("x".into())), "");
    }

    #[test]
    fn unknown_errors_are_internal() {
        let error = anyhow::anyhow!("something else");
        assert_eq!(ErrorCode::classify(&error), ErrorCode::Internal);
        assert_eq!(ErrorCode::Internal.exit_code(), 1);
        assert_eq!(ErrorCode::Internal.hint(&error), None);
    }

    /// Every exit a code produces is one `EXITS` describes.
    #[test]
    fn every_exit_code_is_described() {
        use strum::VariantArray;
        for code in ErrorCode::VARIANTS {
            assert!(
                ErrorCode::EXITS
                    .iter()
                    .any(|(exit, _)| *exit == code.exit_code()),
                "{code} exits {} and EXITS does not describe it",
                code.exit_code()
            );
        }
    }

    #[test]
    fn codes_are_screaming_snake_case() {
        for code in [
            ErrorCode::ProfileNotFound,
            ErrorCode::StsAccessDenied,
            ErrorCode::Internal,
        ] {
            assert!(
                code.as_str()
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c == '_')
            );
        }
    }

    #[test]
    fn a_key_of_another_section_adds_where_it_is_read_to_the_hint() {
        let error = anyhow::Error::from(CoreError::KeyOfAnotherSection {
            message: "config.toml line 3: unknown field `format`".into(),
            key: "format".into(),
            sections: vec!["[[data.*.sources]]".into(), "[auth.*]".into()],
        });
        assert_eq!(ErrorCode::classify(&error), ErrorCode::ConfigInvalid);
        assert_eq!(ErrorCode::ConfigInvalid.exit_code(), 2);
        let hint = ErrorCode::ConfigInvalid.hint(&error).unwrap();
        assert!(hint.starts_with("fix "), "{hint}");
        assert!(
            hint.ends_with(
                "; this kurama reads `format` only in [[data.*.sources]], [auth.*], so the key is misplaced or this binary is older than the configuration"
            ),
            "{hint}"
        );
        let plain = anyhow::Error::from(CoreError::config("unknown field `mfa`"));
        assert!(
            ErrorCode::ConfigInvalid
                .hint(&plain)
                .unwrap()
                .ends_with("`kurama agent setup` lists the keys")
        );
    }

    #[test]
    fn the_audit_log_names_a_policy_refusal_by_its_error_code() {
        assert_eq!(
            ErrorCode::AgentPolicyDenied.as_str(),
            crate::domain::functions::audit::POLICY_REFUSAL_CODE
        );
    }
}
