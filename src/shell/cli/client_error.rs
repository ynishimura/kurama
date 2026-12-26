//! The structured error contract every JSON client shares, and redacted clap
//! usage diagnostics.
use super::error_code::ErrorCode;
use crate::domain::functions::terminal_text::one_line;
use crate::domain::types::{
    approval::Answer,
    database::ServerError,
    dataset::{DataError, SqlFault},
    limits::INPUT_LIST,
};
use crate::shell::oauth_executor::OAuthError;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
struct ErrorDocument {
    #[schemars(range(min = 1, max = 1))]
    schema_version: u8,
    error: ErrorDetails,
}

#[derive(Serialize, JsonSchema)]
struct ErrorDetails {
    code: &'static str,
    category: Category,
    #[schemars(range(min = 1, max = 4))]
    exit_code: u8,
    message: String,
    hint: Option<String>,
    retry: Retry,
    next_actions: Vec<NextAction>,
    /// What the database itself answered, for the failures it caused. Its text
    /// is the server's, cut to one bounded line, and it is never logged.
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<ServerError>,
    /// How long the run lasted, for the failures that end a wait.
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u64>,
    /// The columns the request named, for the same failures, cut to the same
    /// bound as every other list kurama publishes. Empty when it named none:
    /// the query was reading whatever the source has.
    #[serde(skip_serializing_if = "Option::is_none")]
    columns: Option<Vec<String>>,
    /// Columns left out of `columns` by that bound.
    #[serde(skip_serializing_if = "Option::is_none")]
    columns_omitted: Option<usize>,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Category {
    Tool,
    Usage,
    Human,
    Remote,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Retry {
    Never,
    AfterHuman,
    /// The failure happened before anything was sent or done, so repeating the
    /// same call changes nothing that the caller did.
    #[serde(rename = "read_only_retry")]
    ReadOnly,
}

#[derive(Serialize, JsonSchema)]
struct NextAction {
    /// The operation that answers this failure, when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    operation: Option<String>,
    message: String,
}

pub(super) fn document(
    code: ErrorCode,
    message: &str,
    hint: Option<String>,
    data: Option<&DataError>,
    database: Option<&crate::domain::types::database::DbError>,
    oauth: Option<&OAuthError>,
    approval: Option<Answer>,
) -> serde_json::Value {
    let exit = code.exit_code();
    let scan = data.and_then(DataError::scan_context);
    let correction = data
        .and_then(DataError::sql_fault)
        .and_then(SqlFault::next_action);
    let next = correction.or(hint.clone()).unwrap_or_else(|| match code {
        ErrorCode::DataInvalid => "Check the data arguments with `kurama data --help` and the source columns with --describe.",
        ErrorCode::DataFailed => "Check input availability and effective limits with --dry-run, then retry the read explicitly.",
        ErrorCode::DataRejected => "Check S3 permissions and AWS credentials, then retry explicitly.",
        ErrorCode::DbInvalid => "Check the database arguments with `kurama db --help` and the structure with --tables.",
        ErrorCode::DbUnreachable => "Check that the database accepts connections from here; no statement was sent.",
        ErrorCode::DbFailed => "Check the effective limits with --dry-run, then run the call again explicitly; before a write, read the rows it touches.",
        ErrorCode::DbRejected => "Correct the statement or the permissions the database named, then run it again.",
        ErrorCode::ApiHttpError => "The API answered outside 2xx. Read its answer where stdout has it, correct the request or the permissions, then retry explicitly.",
        ErrorCode::ApiGraphqlError => "Read `errors` in the answer on stdout. After a mutation, find out what it changed before you send it again.",
        ErrorCode::ApiPageUnusable => "Read the answer on stdout: it is no page of a JSON list. Correct the target, then retry explicitly.",
        ErrorCode::ArgumentInvalid => "Check the arguments with `kurama <subcommand> --help`, then run it again.",
        ErrorCode::ApiArgumentInvalid => "Check the arguments with `kurama api --help`, and an operation's parameters with --describe.",
        ErrorCode::JqError => "The command had run when its filter failed. Correct --jq; when the command changes something, read what it changed before running it again.",
        ErrorCode::ApiRequestFailed => "No answer came back; check the network and base_url, then retry explicitly.",
        _ if exit == 3 => "Complete the login or MFA action required by this error, then retry explicitly.",
        _ => "Correct the reported configuration or authentication failure, then retry explicitly.",
    }.into());
    let output = ErrorDocument {
        schema_version: 1,
        error: ErrorDetails {
            code: code.as_str(),
            category: match exit {
                2 => Category::Usage,
                3 => Category::Human,
                4 => Category::Remote,
                _ => Category::Tool,
            },
            exit_code: exit,
            message: one_line(message),
            hint: hint.map(|h| one_line(&h)),
            retry: match database {
                // Only a failure whose type says nothing was sent, or nothing
                // was written, invites the caller to read again.
                Some(error) if error.read_only_retry() => Retry::ReadOnly,
                // Both reads of a diagnosis change nothing on AWS.
                _ if matches!(
                    code,
                    ErrorCode::DiagnosisThrottled | ErrorCode::DiagnosisSessionExpired
                ) =>
                {
                    Retry::ReadOnly
                }
                // The API got no request, or answered it with a 401.
                _ if matches!(oauth, Some(OAuthError::Unavailable(_))) => Retry::ReadOnly,
                // The person was asked and has answered.
                _ if approval == Some(Answer::No) => Retry::Never,
                _ if exit == 3 => Retry::AfterHuman,
                _ => Retry::Never,
            },
            next_actions: vec![NextAction {
                operation: database
                    .and_then(|error| error.server())
                    .and_then(ServerError::next_operation)
                    .map(|operation| operation.as_str().to_owned()),
                message: one_line(&next),
            }],
            server: database.and_then(|error| error.server()).cloned(),
            elapsed_ms: scan.map(|scan| scan.elapsed_ms),
            columns: scan.map(|scan| INPUT_LIST.split(&scan.columns).0.to_vec()),
            columns_omitted: scan.map(|scan| INPUT_LIST.split(&scan.columns).1),
        },
    };
    serde_json::to_value(output).expect("typed data error serializes")
}

pub(crate) fn schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(ErrorDocument)).expect("error schema serializes")
}

/// What to type for `--describe=OP` and `--schema=OP` of `kurama api`, which are
/// flags of the operation: the TARGET.
fn find_operation_tip(error: &clap::Error) -> Option<String> {
    use clap::error::{ContextKind, ErrorKind};
    let option = error.get(ContextKind::InvalidArg)?.to_string();
    (error.kind() == ErrorKind::TooManyValues
        && ["--describe", "--schema"].contains(&option.as_str()))
    .then(|| format!("name the operation before it: `kurama api <API> <OP> {option}`"))
}

/// The error with what to type instead, for clap to print.
pub fn add_usage_tip(mut error: clap::Error) -> clap::Error {
    use clap::error::{ContextKind, ContextValue};
    if let Some(tip) = find_operation_tip(&error) {
        error.insert(
            ContextKind::Suggested,
            ContextValue::StyledStrs(vec![tip.into()]),
        );
    }
    error
}

/// What a caller of `jq` is used to write, and what `--jq` does anyway.
const JQ_OPTIONS: [&str; 4] = ["-r", "--raw-output", "-c", "--compact-output"];

pub(super) fn usage_message(error: &clap::Error, subcommand: &str) -> String {
    use clap::error::{ContextKind, ContextValue, ErrorKind};
    // Context values may contain SQL or a signed URL. Only print names and
    // values kurama defines, never the ones it was given, suggestions derived
    // from them, or raw clap text.
    let argument = |kind| {
        error.get(kind).and_then(|value| {
            let text = value.to_string();
            let name = text.split_whitespace().next()?.split('=').next()?;
            let long = name
                .strip_prefix("--")
                .is_some_and(|name| name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
            let short = name.len() == 2 && name.starts_with('-');
            (long || short).then(|| name.to_owned())
        })
    };
    let arg = argument(ContextKind::InvalidArg).unwrap_or_else(|| format!("{subcommand} argument"));
    let defined = |kind| match error.get(kind) {
        Some(ContextValue::Strings(names)) if !names.is_empty() => Some(names.join(", ")),
        _ => None,
    };
    // What is wrong with a filter is all there is to correct it by, and a
    // filter holds no secret.
    if let (Some(reason), "--jq") = (std::error::Error::source(error), arg.as_str()) {
        return format!("{reason}; nothing was run");
    }
    let detail = match error.kind() {
        ErrorKind::ArgumentConflict => match argument(ContextKind::PriorArg) {
            Some(prior) => format!("{arg} cannot be used with {prior}"),
            None => format!("{arg} conflicts with another {subcommand} argument"),
        },
        // clap has the empty text for a value that is not there.
        ErrorKind::InvalidValue
            if error
                .get(ContextKind::InvalidValue)
                .is_some_and(|value| value.to_string().is_empty()) =>
        {
            format!("{arg} needs a value")
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            match defined(ContextKind::ValidValue) {
                Some(values) => format!("invalid value for {arg}; it is one of {values}"),
                None => format!("invalid value for {arg}; check its type or range"),
            }
        }
        ErrorKind::UnknownArgument if JQ_OPTIONS.contains(&arg.as_str()) => {
            format!(
                "unknown argument {arg}; --jq prints a string raw and any other result on one line"
            )
        }
        ErrorKind::UnknownArgument => format!("unknown argument {arg}"),
        ErrorKind::TooFewValues | ErrorKind::InvalidUtf8 => {
            format!("invalid or missing value for {arg}")
        }
        ErrorKind::TooManyValues => match find_operation_tip(error) {
            Some(tip) => format!("{arg} takes no value; {tip}"),
            None => format!("too many values for {arg}"),
        },
        ErrorKind::MissingRequiredArgument => match defined(ContextKind::InvalidArg) {
            Some(names) => format!("{subcommand} needs {names}"),
            None => format!("a required {subcommand} argument is missing"),
        },
        _ => format!("invalid {subcommand} arguments"),
    };
    format!("{detail}; consult kurama {subcommand} --help")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_usage_names_the_option_without_echoing_secret_values() {
        for value in ["0", "SECRET_IN_SIGNED_URL"] {
            let error = crate::build_command()
                .try_get_matches_from(["kurama", "data", "--threads", value, "--json"])
                .unwrap_err();
            let message = usage_message(&error, "data");
            assert!(message.contains("--threads"), "{message}");
            assert!(message.contains("type or range"), "{message}");
            assert!(message.ends_with("consult kurama data --help"), "{message}");
            assert!(!message.contains("SECRET_IN_SIGNED_URL"));
        }
    }

    #[test]
    fn a_filter_error_says_what_to_correct() {
        for (args, says) in [
            (vec!["--jq"], "--jq needs a value; consult"),
            (vec!["--jq", ".[0"], "invalid jq filter \".[0\": expected"),
            (vec!["--jq", ".", "-r"], "unknown argument -r; --jq prints"),
            (vec!["--jq", ".", "-c"], "unknown argument -c; --jq prints"),
            (vec!["--jq", ".", "-x"], "unknown argument -x; consult"),
        ] {
            let args = ["kurama", "audit"].into_iter().chain(args);
            let error = crate::build_command()
                .try_get_matches_from(args)
                .unwrap_err();
            let message = usage_message(&error, "audit");
            assert!(message.starts_with(says), "{message}");
        }
    }

    #[test]
    fn an_operation_given_to_a_flag_is_answered_with_the_command() {
        let refuse = |words: &[&str]| {
            crate::build_command()
                .try_get_matches_from(["kurama", "api", "pets"].iter().chain(words))
                .unwrap_err()
        };
        for option in ["--describe", "--schema"] {
            let command = format!("`kurama api <API> <OP> {option}`");
            let error = refuse(&[&format!("{option}=SECRET"), "--json"]);
            assert_eq!(
                usage_message(&error, "api"),
                format!(
                    "{option} takes no value; name the operation before it: {command}; consult kurama api --help"
                )
            );
            let printed = add_usage_tip(error).to_string();
            let tip = format!("\n  tip: name the operation before it: {command}\n");
            assert!(printed.contains(&tip), "{printed}");
        }
        let error = refuse(&["--skill=SECRET"]);
        assert_eq!(
            usage_message(&error, "api"),
            "too many values for --skill; consult kurama api --help"
        );
        assert!(!add_usage_tip(error).to_string().contains("tip:"));
    }

    #[test]
    fn a_value_out_of_a_list_is_answered_with_the_list() {
        let error = crate::build_command()
            .try_get_matches_from(["kurama", "status", "--kind", "SECRET", "--json"])
            .unwrap_err();
        assert_eq!(
            usage_message(&error, "status"),
            "invalid value for --kind; it is one of data, db, s3; consult kurama status --help"
        );
    }

    #[test]
    fn usage_diagnostics_name_the_subcommand_that_failed() {
        let error = crate::build_command()
            .try_get_matches_from(["kurama", "env"])
            .unwrap_err();
        let message = usage_message(&error, "db");
        assert_eq!(message, "db needs <PROFILE>; consult kurama db --help");
    }
}
