//! CLI data arguments and JSON requests, converted to the same typed operation.
// Without analytics nothing runs a request; the parser stays so that
// `kurama data` is refused with a DATA_INVALID line.
#![cfg_attr(not(feature = "analytics"), allow(dead_code))]
use crate::domain::functions::completion_candidates::ProfileScope;
use crate::domain::functions::found_file::is_data_path;
use crate::domain::functions::operation_command::option_words;
use crate::domain::types::dataset::{DataArgs, DataError, DataRequest, InvalidInput};
use crate::shell::cli::client::{self, RequestReadFailure};
use crate::shell::cli::completion;
use clap::{Arg, ArgAction, ArgGroup, ArgMatches, Command, ValueHint};
use clap_complete::engine::ArgValueCandidates;

const STRINGS: &[&str] = &[
    "aws-profile",
    "s3-source",
    "region",
    "file",
    "export",
    "delimiter",
    "comment",
    "date-format",
    "timestamp-format",
    "memory-limit",
    "max-temp-directory-size",
];
const NUMBERS: &[&str] = &[
    "threads",
    "timeout",
    "max-rows",
    "max-result-bytes",
    "max-source-objects",
    "max-source-bytes",
];
const OPERATIONS: &[&str] = &[
    "tables", "describe", "preview", "summary", "query", "file", "explore",
];

pub fn command() -> Command {
    let command = Command::new("data")
        .about("Analyze local/S3 CSV, JSONL and Parquet, and local SQLite files, using embedded DuckDB")
        .arg(
            Arg::new("workspace")
                .value_name("WORKSPACE_OR_INPUT")
                .num_args(1..)
                .value_hint(ValueHint::AnyPath)
                .add(ArgValueCandidates::new(completion::workspaces))
                .help("Workspace name, or input files: local path/glob, s3:// URI or S3 HTTPS URL")
                .conflicts_with("from"),
        );
    let mut command = client::envelope_args(
        command,
        "Read a typed JSON request; '-' reads stdin without putting the input URL in argv",
        "Show static inputs and limits without opening files or acquiring credentials",
    )
        .arg(Arg::new("tables").long("tables").action(ArgAction::SetTrue).help("List the registered source tables"))
        .arg(
            Arg::new("explore")
                .long("explore")
                .action(ArgAction::SetTrue)
                .help("Open the explorer on a terminal; a workspace without an operation does too")
                .conflicts_with_all(["json", "jq", "dry-run", "columns", "export"]),
        )
        .arg(
            Arg::new("explain")
                .long("explain")
                .action(ArgAction::SetTrue)
                .help("Show the plan for --query/--file instead of executing it")
                .conflicts_with("export"),
        )
        .group(ArgGroup::new("operation").args(OPERATIONS))
        .after_help("Examples:\n  kurama data ./events.jsonl\n  kurama data ./orders.parquet --describe\n  kurama data 's3://bucket/key.parquet' --aws-profile dev\n  kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --jq '.rows'\n  kurama data ./events.csv ./shop.db --query 'SELECT c.name, count(*) FROM events e JOIN shop.customers c ON c.id = e.customer_id GROUP BY c.name'\n  kurama data lake --preview orders\n  kurama data ./orders.csv --explore\n\nAd-hoc inputs default to a preview of at most 100 rows. A workspace name without an operation opens the explorer on a terminal; elsewhere it needs one.\nTABLE may be omitted when there is exactly one table. --dry-run never reads inputs.\nS3 HTTPS URLs are converted to s3://; URL credentials are discarded. An AWS profile or S3 source is still required.\nPasting a signed URL into argv can expose it in shell history; use --request - to pass it through stdin.");
    for (name, value, help) in [
        (
            "from",
            "INPUT",
            "Ad-hoc local path/glob, s3:// URI or S3 HTTPS URL; repeat for several. A file is the SQL table of its own name, orders for orders.csv, and data when it is the only input; the tables of shop.db are shop.<table>",
        ),
        (
            "aws-profile",
            "PROFILE",
            "AWS profile for S3; never inferred from the bucket name or environment",
        ),
        ("s3-source", "NAME", "Use aws_profile/region from [s3.NAME]"),
        (
            "region",
            "REGION",
            "Override the configured region; otherwise use the AWS profile region",
        ),
        ("file", "SQL_FILE", "Read one SELECT from a SQL file"),
        (
            "query",
            "SQL",
            "Run one read-only SELECT over the source tables",
        ),
        (
            "export",
            "LOCAL_FILE",
            "Export the full query to a new .csv/.parquet file without overwriting",
        ),
        ("delimiter", "CHAR", "CSV field delimiter"),
        (
            "comment",
            "CHAR",
            "CSV comment character; '' takes nothing for a comment",
        ),
        ("date-format", "FORMAT", "CSV date format, e.g. %Y-%m-%d"),
        ("timestamp-format", "FORMAT", "CSV timestamp format"),
        (
            "memory-limit",
            "SIZE",
            "DuckDB memory limit (default 1GB; not a process RSS limit)",
        ),
        (
            "max-temp-directory-size",
            "SIZE",
            "Maximum DuckDB spill size (default 10GB)",
        ),
    ] {
        // `Other` is how an argument says its value cannot be completed;
        // leaving `Unknown` would silently stop completing instead.
        let hint = match name {
            "from" => ValueHint::AnyPath,
            "file" | "export" => ValueHint::FilePath,
            _ => ValueHint::Other,
        };
        let mut arg = Arg::new(name)
            .long(name)
            .value_name(value)
            .value_hint(hint)
            // SQL can start with a comment.
            .allow_hyphen_values(name == "query")
            .help(help);
        if name == "aws-profile" {
            arg = arg
                .value_hint(ValueHint::Unknown)
                .add(ArgValueCandidates::new(|| {
                    completion::profiles(ProfileScope::Aws)
                }));
        }
        command = command.arg(arg);
    }
    for (name, help) in [
        (
            "describe",
            "Show column names and types; TABLE is optional when there is one table",
        ),
        (
            "preview",
            "Show the first rows (default at most 100); TABLE is optional when there is one table",
        ),
        (
            "summary",
            "Scan all input rows for column statistics; TABLE is optional when there is one table",
        ),
    ] {
        command = command.arg(
            Arg::new(name)
                .long(name)
                .value_name("TABLE")
                .num_args(0..=1)
                .default_missing_value("")
                // The table names come from the sources of this very run.
                .value_hint(ValueHint::Other)
                .help(help),
        );
    }
    for (name, help) in [
        ("threads", "DuckDB worker threads (default 2)"),
        (
            "timeout",
            "Input/query deadline in seconds after authentication (default 60)",
        ),
        (
            "max-rows",
            "Maximum returned rows (default 1000; preview defaults to at most 100)",
        ),
        (
            "max-result-bytes",
            "Maximum serialized result rows in bytes (minimum 2; default 8388608)",
        ),
        (
            "max-source-objects",
            "Maximum input candidates to examine (default 1000)",
        ),
        (
            "max-source-bytes",
            "Maximum size of the objects an operation reads in full (default 10737418240; not transfer bytes, and not applied to metadata operations or Parquet; a SQLite file counts whole)",
        ),
    ] {
        command = command.arg(
            Arg::new(name)
                .long(name)
                .value_name("N")
                .help(help)
                .value_hint(ValueHint::Other)
                .value_parser(clap::value_parser!(u64).range(1..)),
        );
    }
    for (name, help) in [
        ("header", "Whether the CSV input has a header row"),
        (
            "allow-spill",
            "Allow DuckDB to use temporary disk space (default true)",
        ),
    ] {
        command = command.arg(
            Arg::new(name)
                .long(name)
                .help(help)
                .value_parser(clap::value_parser!(bool)),
        );
    }
    for (name, value, help) in [
        (
            "type",
            "COLUMN=TYPE",
            "Override a CSV column type; repeat for multiple columns",
        ),
        (
            "columns",
            "COLUMN",
            "Select a preview column; repeat for multiple columns",
        ),
    ] {
        command = command.arg(
            Arg::new(name)
                .long(name)
                .value_name(value)
                // Column names come from the input files of this very run.
                .value_hint(ValueHint::Other)
                .help(help)
                .action(ArgAction::Append),
        );
    }
    let conflicts: Vec<_> = STRINGS
        .iter()
        .chain(NUMBERS)
        .copied()
        .chain([
            "from",
            "tables",
            "describe",
            "preview",
            "summary",
            "query",
            "explain",
            "header",
            "allow-spill",
            "type",
            "columns",
            "explore",
        ])
        .collect();
    command
        .mut_arg("max-result-bytes", |arg| {
            arg.value_parser(clap::value_parser!(u64).range(2..))
        })
        .mut_arg("threads", |arg| {
            arg.value_parser(clap::value_parser!(u64).range(1..=u32::MAX as u64))
        })
        .mut_arg("request", |arg| arg.conflicts_with_all(conflicts))
        .mut_arg("aws-profile", |arg| arg.conflicts_with("s3-source"))
        .mut_arg("from", |arg| arg.action(ArgAction::Append))
}

/// Whether the command is for the explorer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Explore {
    No,
    /// `--explore`.
    Asked,
    /// Nothing but the inputs was named: the explorer for a person at a
    /// terminal, and a missing operation for anyone else.
    OnTerminal,
}

#[derive(Clone)]
pub struct DataCommand {
    pub workspace: Option<String>,
    pub json: bool,
    pub dry_run: bool,
    pub explore: Explore,
    request_file: Option<String>,
    request: Option<DataRequest>,
    type_overrides: Vec<String>,
}
impl std::fmt::Debug for DataCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataCommand { input: [REDACTED] }")
    }
}
impl DataCommand {
    pub fn parse(matches: &ArgMatches) -> Self {
        let string = |name: &str| matches.get_one::<String>(name).cloned();
        let number = |name: &str| matches.get_one::<u64>(name).copied();
        let strings = |name: &str| -> Vec<String> {
            let values = matches.get_many(name).unwrap_or_default();
            values.cloned().collect()
        };
        let mut args = DataArgs {
            from: strings("from"),
            aws_profile: string("aws-profile"),
            s3_source: string("s3-source"),
            region: string("region"),
            file: string("file"),
            export: string("export"),
            delimiter: string("delimiter"),
            comment: string("comment"),
            date_format: string("date-format"),
            timestamp_format: string("timestamp-format"),
            memory_limit: string("memory-limit"),
            max_temp_directory_size: string("max-temp-directory-size"),
            threads: number("threads").map(|v| v as u32),
            query_timeout_secs: number("timeout"),
            max_rows: number("max-rows").map(|v| v as usize),
            max_result_bytes: number("max-result-bytes").map(|v| v as usize),
            max_source_objects: number("max-source-objects").map(|v| v as usize),
            max_source_bytes: number("max-source-bytes"),
            header: matches.get_one::<bool>("header").copied(),
            allow_spill: matches.get_one::<bool>("allow-spill").copied(),
            ..DataArgs::default()
        };
        let mut workspace = None;
        for input in strings("workspace") {
            // A second name is no workspace either: `plan` refuses the two.
            if workspace.is_none() && !is_data_path(&input) {
                workspace = Some(input);
            } else {
                args.from.push(input);
            }
        }
        args.explain = matches.get_flag("explain");
        args.columns = strings("columns");
        args.sql = matches.get_one::<String>("query").cloned();
        let request_file = matches.get_one::<String>("request").cloned();
        let mut explore = Explore::No;
        let request = if matches.get_flag("explore") {
            explore = Explore::Asked;
            Some(DataRequest::Tables(args))
        } else if matches.get_flag("tables") {
            Some(DataRequest::Tables(args))
        } else if let Some(table) = matches.get_one::<String>("describe") {
            args.table = (!table.is_empty()).then(|| table.clone());
            Some(DataRequest::Describe(args))
        } else if let Some(table) = matches.get_one::<String>("preview") {
            args.table = (!table.is_empty()).then(|| table.clone());
            Some(DataRequest::Preview(args))
        } else if let Some(table) = matches.get_one::<String>("summary") {
            args.table = (!table.is_empty()).then(|| table.clone());
            Some(DataRequest::Summary(args))
        } else if args.sql.is_some() || args.file.is_some() {
            Some(DataRequest::Query(args))
        } else if matches.get_flag("dry-run") {
            Some(DataRequest::Tables(args))
        } else if !args.from.is_empty() {
            Some(DataRequest::Preview(args))
        } else if workspace.is_some() && request_file.is_none() && !matches.get_flag("json") {
            explore = Explore::OnTerminal;
            Some(DataRequest::Tables(args))
        } else {
            None
        };
        Self {
            workspace,
            explore,
            json: matches.get_flag("json"),
            dry_run: matches.get_flag("dry-run"),
            request_file,
            request,
            type_overrides: strings("type"),
        }
    }

    /// The request, and the region a regional S3 HTTPS input named.
    pub fn read_request(&self) -> Result<(DataRequest, Option<String>), DataError> {
        let mut request = if let Some(path) = &self.request_file {
            if self
                .request
                .as_ref()
                .is_some_and(|r| !r.args().from.is_empty())
            {
                return Err(DataError::Invalid(InvalidInput::PositionalRequestConflict));
            }
            let text = client::read_request_text(path).map_err(|failure| match failure {
                RequestReadFailure::Stdin(source) => DataError::from(source),
                RequestReadFailure::File(source) => request_file_error(path, source),
            })?;
            serde_json::from_str(&text)
                .map_err(|_| DataError::Invalid(InvalidInput::InvalidRequest))?
        } else {
            self.request
                .clone()
                .ok_or(DataError::Invalid(InvalidInput::OperationRequired))?
        };
        let args = match &mut request {
            DataRequest::Tables(a)
            | DataRequest::Describe(a)
            | DataRequest::Preview(a)
            | DataRequest::Summary(a)
            | DataRequest::Query(a) => a,
        };
        let mut regions = vec![];
        for input in &mut args.from {
            let (path, region) = normalize_input(input)?;
            if path.starts_with("s3://") {
                regions.push(region);
            }
            *input = path;
        }
        // One region is for one bucket: of several, S3 names each.
        let url_region = match regions.as_mut_slice() {
            [region] => region.take(),
            _ => None,
        };
        for spec in &self.type_overrides {
            let (name, ty) = spec
                .split_once('=')
                .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                .ok_or(DataError::Invalid(InvalidInput::InvalidTypeOverride))?;
            if args.types.insert(name.into(), ty.into()).is_some() {
                return Err(DataError::Invalid(InvalidInput::DuplicateTypeOverride));
            }
        }
        request.validate()?;
        // SQL files are request input; resolve their errors before starting the
        // engine. A static plan does not read them.
        if !self.dry_run
            && let DataRequest::Query(args) = &mut request
            && let Some(path) = args.file.take()
        {
            args.sql = Some(read_request_file(&path)?);
        }
        Ok((request, url_region))
    }
}

/// The words of a `kurama data` that reads the same inputs under the same
/// options, without its operation: `parse` reads them back to `args`.
pub fn input_words(workspace: Option<&str>, args: &DataArgs) -> Vec<String> {
    let DataArgs {
        from,
        aws_profile,
        s3_source,
        region,
        // The operation's own.
        table: _,
        columns: _,
        sql: _,
        file: _,
        explain: _,
        export: _,
        types,
        delimiter,
        comment,
        header,
        date_format,
        timestamp_format,
        memory_limit,
        threads,
        query_timeout_secs,
        max_rows,
        max_result_bytes,
        max_temp_directory_size,
        allow_spill,
        max_source_objects,
        max_source_bytes,
    } = args;
    let mut words = vec!["kurama".to_owned(), "data".to_owned()];
    words.extend(workspace.map(str::to_owned));
    let is_positional = |input: &String| is_data_path(input) && !input.starts_with('-');
    if from.iter().all(is_positional) {
        words.extend(from.iter().cloned());
    } else {
        words.extend(
            from.iter()
                .flat_map(|input| option_words("--from", input.clone())),
        );
    }
    let mut option = |name: &str, value: Option<String>| {
        words.extend(
            value
                .into_iter()
                .flat_map(|v| option_words(&format!("--{name}"), v)),
        );
    };
    let number = |value: &Option<u64>| value.map(|value| value.to_string());
    let count = |value: &Option<usize>| value.map(|value| value.to_string());
    let switch = |value: &Option<bool>| value.map(|value| value.to_string());
    option("aws-profile", aws_profile.clone());
    option("s3-source", s3_source.clone());
    option("region", region.clone());
    for (column, ty) in types {
        option("type", Some(format!("{column}={ty}")));
    }
    option("delimiter", delimiter.clone());
    option("comment", comment.clone());
    option("header", switch(header));
    option("date-format", date_format.clone());
    option("timestamp-format", timestamp_format.clone());
    option("memory-limit", memory_limit.clone());
    option("threads", threads.map(|value| value.to_string()));
    option("timeout", number(query_timeout_secs));
    option("max-rows", count(max_rows));
    option("max-result-bytes", count(max_result_bytes));
    option("max-temp-directory-size", max_temp_directory_size.clone());
    option("allow-spill", switch(allow_spill));
    option("max-source-objects", count(max_source_objects));
    option("max-source-bytes", number(max_source_bytes));
    words
}

fn read_request_file(path: &str) -> Result<String, DataError> {
    std::fs::read_to_string(path).map_err(|source| request_file_error(path, source))
}

/// A request or SQL file the run was told to read and could not.
fn request_file_error(path: &str, source: std::io::Error) -> DataError {
    if client::is_unopenable(&source) {
        InvalidInput::RequestFile {
            path: path.into(),
            source,
        }
        .into()
    } else {
        DataError::InputIo {
            path: path.into(),
            source,
        }
    }
}

/// Interpret an S3 HTTPS URL as a key and, for a regional endpoint, as the
/// region the bucket lives in; never as a source of credentials.
fn normalize_input(input: &str) -> Result<(String, Option<String>), DataError> {
    if !input.starts_with("https://") {
        return Ok((input.into(), None));
    }
    let invalid = || DataError::Invalid(InvalidInput::UnsupportedS3Url);
    let url = url::Url::parse(input).map_err(|_| invalid())?;
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return Err(invalid());
    }
    if url
        .query_pairs()
        .any(|(name, _)| matches!(name.as_ref(), "versionId" | "partNumber"))
    {
        return Err(DataError::Invalid(InvalidInput::UnsupportedS3UrlVersion));
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let host = host
        .strip_suffix(".amazonaws.com")
        .or_else(|| host.strip_suffix(".amazonaws.com.cn"))
        .ok_or_else(invalid)?;
    // Use the original path: URL parsers normalize dot segments, which are valid S3 keys.
    let path = input
        .split(['?', '#'])
        .next()
        .unwrap()
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .map(|(_, path)| path)
        .ok_or_else(invalid)?;
    // `s3.<region>` and `<bucket>.s3.<region>`; the global `s3` names no region.
    let (bucket, key, region) = if is_s3_endpoint(host) {
        let (bucket, key) = path.split_once('/').ok_or_else(invalid)?;
        (bucket, key, host.strip_prefix("s3."))
    } else {
        let (bucket, suffix) = host.rsplit_once(".s3").ok_or_else(invalid)?;
        if !is_s3_endpoint(&format!("s3{suffix}")) {
            return Err(invalid());
        }
        (bucket, path, suffix.strip_prefix('.'))
    };
    let key = percent_encoding::percent_decode_str(key)
        .decode_utf8()
        .map_err(|_| invalid())?;
    if key.contains(['*', '?', '[', '\0']) {
        return Err(DataError::Invalid(InvalidInput::S3UrlGlob));
    }
    let uri = format!("s3://{bucket}/{key}");
    crate::adapters::aws::s3_data::split_uri(&uri)?;
    Ok((uri, region.map(str::to_owned)))
}

fn is_s3_endpoint(host: &str) -> bool {
    host == "s3"
        || host.strip_prefix("s3.").is_some_and(|region| {
            region
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && region.rsplit_once('-').is_some_and(|(prefix, number)| {
                    prefix.contains('-')
                        && !number.is_empty()
                        && number.bytes().all(|b| b.is_ascii_digit())
                })
        })
}

#[cfg(test)]
#[path = "data_command_tests.rs"]
mod tests;
