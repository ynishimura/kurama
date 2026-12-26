//! One ephemeral DuckDB session: restricted file views, in-memory S3 secrets and atomic local exports.
mod appender;
mod cell;
pub mod connection;
mod engine_type;
mod handles;
mod parquet_summary;
mod refusal;
mod result;
mod sql;
mod sqlite_tables;
mod transfer;
mod unread_text;
mod value_text;

use crate::domain::types::{
    Credentials, TableName,
    dataset::{
        DataError, DataFormat, DataLimits, DataOperation, DataPayload, DataRequest, DataSource,
        EngineInfo, ExportInfo, InputFile, InvalidInput, ScanContext, sql_string,
    },
};
use connection::{Cancellation, Connection};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};
pub use transfer::Transfer;
use zeroize::Zeroizing;

pub struct S3Access {
    pub credentials: Credentials,
    /// Every bucket read, and the region it is read in.
    pub regions: BTreeMap<String, String>,
    #[cfg(feature = "test-fakes")]
    pub endpoint: Option<String>,
}

pub struct Analysis {
    pub sources: Vec<DataSource>,
    pub files: Vec<InputFile>,
    pub limits: DataLimits,
    pub request: DataRequest,
    pub s3: Option<S3Access>,
}

pub struct CompletedAnalysis {
    pub result: DataPayload,
    /// The sources, with the lines that are missing from the result.
    pub sources: Vec<DataSource>,
    pub export: Option<(tempfile::NamedTempFile, PathBuf)>,
    /// What httpfs moved, when the engine's HTTP log could be read.
    pub transfer: Option<Transfer>,
}

/// The columns a request names, published as soon as the statement is parsed.
///
/// The worker runs on its own thread and its result is discarded when a wait
/// is cancelled, so this is the only way a timeout can still say which columns
/// the query was reading.
#[derive(Default)]
pub struct ScannedColumns(Mutex<Vec<String>>);

impl ScannedColumns {
    fn publish(&self, columns: Vec<String>) {
        *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = columns;
    }

    /// What the run was doing, for an error that ends a wait.
    pub fn context(&self, start: Instant) -> ScanContext {
        ScanContext {
            elapsed_ms: start.elapsed().as_millis() as u64,
            columns: self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone(),
        }
    }
}

pub fn execute(
    mut analysis: Analysis,
    cancel: Arc<Cancellation>,
    scanned: &ScannedColumns,
) -> Result<CompletedAnalysis, DataError> {
    let session = tempfile::Builder::new().prefix("kurama-data-").tempdir()?;
    let destination = analysis.request.args().export.as_deref().map(Path::new);
    let temporary = prepare_export(destination)?;
    let connection = Connection::open(
        &engine_settings(&analysis.limits, session.path()),
        cancel.clone(),
    )?;
    connection.execute("SET enable_progress_bar=false", "output settings")?;
    // The engine's own HTTP log is the only place the range reads it issues
    // can be counted; nothing else is logged, and a local run logs nothing.
    let measured = analysis.s3.is_some()
        && match transfer::start_logging(&connection) {
            Ok(()) => true,
            Err(error) => {
                tracing::debug!(%error, "HTTP accounting could not be enabled");
                false
            }
        };
    if !measured {
        connection.execute("SET enable_logging=false", "output settings")?;
    }
    if let Some(access) = &analysis.s3 {
        load_s3(
            &connection,
            session.path(),
            access,
            analysis.limits.query_timeout_secs,
        )?;
    }
    let (sources, files) = (&mut analysis.sources, &mut analysis.files);
    let timeout = analysis.limits.query_timeout_secs;
    let mut sqlite_files = sqlite_tables::open_all(sources, files, timeout, &cancel)?;
    restrict_paths(&connection, &analysis.files, temporary.as_ref())?;
    let known = analysis.sources.iter().flat_map(DataSource::table_names);
    let known: Vec<_> = known.collect();
    let selected = analysis.request.selected_table(&analysis.sources)?;
    let statement = match &analysis.request {
        DataRequest::Query(args) => {
            let sql = args.sql.as_deref().expect("validated inline or file SQL");
            let tree = connection.parse_select(sql, &known)?;
            scanned.publish(sql::referenced_columns(&tree));
            Some((sql, tree))
        }
        DataRequest::Preview(args) => {
            scanned.publish(args.columns.clone());
            None
        }
        _ => None,
    };
    let operation = analysis.request.operation();
    let is_of_every_table = matches!(analysis.request, DataRequest::Columns(_));
    let (mut read, mut mixed) = (vec![], vec![]);
    for source in &mut analysis.sources {
        cancel.check()?;
        let mut tables = source.table_names();
        tables.retain(|table| match &statement {
            Some((_, tree)) => sql::reads_table(tree, table),
            // Its second name is the same table.
            None if is_of_every_table => source.alias.as_ref() != Some(&table.name),
            None => selected.as_ref() == Some(table),
        });
        read.extend(tables.clone());
        if let Some(file) = sqlite_files.remove(&source.name) {
            let max_rows = analysis.limits.max_rows;
            mixed.extend(file.copy(&connection, &tables, source, operation, max_rows)?);
            continue;
        }
        let of_source = |file: &&InputFile| file.source == source.name;
        let files: Vec<_> = analysis.files.iter().filter(of_source).collect();
        if !tables.is_empty() && operation != DataOperation::Explain && !is_of_every_table {
            unread_text::note_unread(&connection, source, &files)
                .map_err(|error| name_csv_options(error, source))?;
        }
        // A view opens its files, so the second name of a source has one only
        // for a statement that reads it.
        if tables.is_empty() {
            tables.extend(source.table_names().into_iter().take(1));
        }
        for table in &tables {
            connection
                .execute(&sql::view_sql(table, source, &files), "source schema")
                .map_err(|error| name_csv_options(error, source))?;
        }
    }
    if let Some((sql, tree)) = &statement {
        connection.bind_select(sql, tree, &read, &mixed)?;
    }
    let query = sql::query_sql(&analysis.request, selected.as_ref(), &known);
    let (result, export) = if let (Some(file), Some(destination)) = (&temporary, destination) {
        (
            None,
            Some(
                export_query(&connection, &query, file, destination)
                    .map_err(|error| refusal::explain_types(error, &mixed))?,
            ),
        )
    } else {
        (
            Some(
                result::collect(&connection, &query, &analysis.limits).map_err(|error| {
                    match (&analysis.request, &selected) {
                        (DataRequest::Preview(args), Some(table)) => {
                            refusal::explain_preview(&connection, table, &args.columns)
                                .map_or(error, Into::into)
                        }
                        _ => refusal::explain_types(error, &mixed),
                    }
                })?,
            ),
            None,
        )
    };
    cancel.check()?;
    let parquet = match (operation, &selected) {
        (DataOperation::Describe, Some(table)) => describe_parquet(&connection, &analysis, table)?,
        _ => None,
    };
    cancel.check()?;
    verify_local_inputs(&analysis.files)?;
    let transfer = measured
        .then(|| transfer::read(&connection, &analysis.limits))
        .flatten();
    Ok(CompletedAnalysis {
        transfer,
        sources: analysis.sources,
        result: DataPayload {
            result,
            export,
            parquet,
            engine: EngineInfo {
                name: "duckdb".into(),
                version: Connection::version(),
            },
        },
        export: temporary.zip(destination.map(Path::to_path_buf)),
    })
}

/// `--describe` returns a logical schema. For Parquet that says nothing about
/// what the next query costs, so the footers of the described source are read
/// as well.
fn describe_parquet(
    connection: &Connection,
    analysis: &Analysis,
    table: &TableName,
) -> Result<Option<crate::domain::types::dataset::ParquetSummary>, DataError> {
    let mut parquet = analysis.sources.iter();
    let described = parquet.find(|source| {
        source.format == Some(DataFormat::Parquet) && source.table_names().contains(table)
    });
    let Some(described) = described else {
        return Ok(None);
    };
    let files = analysis.files.iter();
    let files = files.filter(|file| file.source == described.name).cloned();
    parquet_summary::read(connection, &files.collect::<Vec<_>>(), &analysis.limits).map(Some)
}

fn prepare_export(
    destination: Option<&Path>,
) -> Result<Option<tempfile::NamedTempFile>, DataError> {
    let Some(path) = destination else {
        return Ok(None);
    };
    if path.exists() {
        return Err(InvalidInput::ExportExists.into());
    }
    Ok(Some(tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?))
}

fn engine_settings(limits: &DataLimits, directory: &Path) -> Vec<(&'static str, String)> {
    vec![
        ("memory_limit", limits.memory_limit.clone()),
        ("threads", limits.threads.to_string()),
        (
            "max_temp_directory_size",
            limits.max_temp_directory_size.clone(),
        ),
        (
            "temp_directory",
            if limits.allow_spill {
                directory.join("spill").to_string_lossy().into_owned()
            } else {
                String::new()
            },
        ),
        ("autoinstall_known_extensions", "false".into()),
        ("autoload_known_extensions", "false".into()),
        ("allow_persistent_secrets", "false".into()),
        ("allow_unredacted_secrets", "false".into()),
        (
            "secret_directory",
            directory.join("secrets").to_string_lossy().into_owned(),
        ),
    ]
}

/// The CA bundles httpfs looks for, in its order. It reads one to verify
/// S3's certificate, which external access being off forbids unless the
/// bundle is an allowed path.
const CA_BUNDLES: [&str; 5] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

fn ca_bundle() -> Option<&'static str> {
    CA_BUNDLES
        .into_iter()
        .find(|bundle| Path::new(bundle).is_file())
}

fn restrict_paths(
    connection: &Connection,
    files: &[InputFile],
    output: Option<&tempfile::NamedTempFile>,
) -> Result<(), DataError> {
    // The engine checks the pattern, and then the file it found.
    let mut paths = files
        .iter()
        .flat_map(|file| [sql_string(&file.uri), sql::path_sql(file)])
        .collect::<Vec<_>>();
    if let Some(file) = output {
        paths.push(sql_string(&file.path().canonicalize()?.to_string_lossy()));
    }
    if files.iter().any(|file| file.uri.starts_with("s3://"))
        && let Some(bundle) = ca_bundle()
    {
        paths.push(sql_string(bundle));
    }
    connection.execute(
        &format!("SET allowed_paths = [{}]", paths.join(",")),
        "read restrictions",
    )?;
    connection.execute(
        "SET enable_external_access = false; SET lock_configuration = true",
        "configuration lock",
    )
}

fn export_query(
    connection: &Connection,
    query: &str,
    file: &tempfile::NamedTempFile,
    destination: &Path,
) -> Result<ExportInfo, DataError> {
    // DuckDB parses the validated SELECT as a view, including trailing comments.
    connection.execute(
        &format!("CREATE TEMP VIEW \"__kurama_export\" AS {query}"),
        "export query",
    )?;
    let format = if destination
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("parquet"))
    {
        "PARQUET"
    } else {
        "CSV, HEADER true"
    };
    // The owned file provides atomic publication; DuckDB needs no additional tmp_ path.
    connection.execute(
        &format!(
            "COPY \"__kurama_export\" TO {} (FORMAT {format}, USE_TMP_FILE false)",
            sql_string(&file.path().canonicalize()?.to_string_lossy())
        ),
        "export",
    )?;
    Ok(ExportInfo {
        path: destination.to_string_lossy().into_owned(),
        bytes: file.as_file().metadata()?.len(),
    })
}

fn verify_local_inputs(files: &[InputFile]) -> Result<(), DataError> {
    for input in files.iter().filter(|file| !file.uri.starts_with("s3://")) {
        let now = super::data_inputs::local_file(&input.source, Path::new(&input.uri))?;
        if now.size != input.size || now.modified != input.modified {
            return Err(DataError::Changed);
        }
    }
    Ok(())
}

fn append_literal(output: &mut String, value: &str) {
    output.push('\'');
    for character in value.chars() {
        output.push(character);
        if character == '\'' {
            output.push('\'');
        }
    }
    output.push('\'');
}

fn load_s3(
    connection: &Connection,
    directory: &Path,
    access: &S3Access,
    timeout: u64,
) -> Result<(), DataError> {
    let extension = directory.join("httpfs.duckdb_extension");
    let mut output = fs::File::create(&extension)?;
    let mut archive =
        flate2::read::GzDecoder::new(include_bytes!(env!("KURAMA_HTTPFS_ARCHIVE_PATH")).as_slice());
    std::io::copy(&mut archive, &mut output)?;
    output.flush()?;
    // DuckDB verifies the extension signature and ABI as well as our build hash.
    connection.execute(
        &format!("LOAD {}", sql_string(&extension.to_string_lossy())),
        "loading bundled httpfs",
    )?;
    connection.execute(
        &format!("SET http_retries=0; SET http_timeout={timeout}"),
        "HTTP limits",
    )?;
    for (i, (bucket, region)) in access.regions.iter().enumerate() {
        let mut sql = Zeroizing::new(format!(
            "CREATE TEMPORARY SECRET kurama_s3_{i} (TYPE s3, PROVIDER config"
        ));
        for (key, value) in [
            ("KEY_ID", access.credentials.access_key_id()),
            ("SECRET", access.credentials.secret_access_key()),
            (
                "SESSION_TOKEN",
                access.credentials.session_token().unwrap_or(""),
            ),
            ("REGION", region.as_str()),
            ("SCOPE", &format!("s3://{bucket}/")),
        ] {
            sql.push_str(", ");
            sql.push_str(key);
            sql.push(' ');
            append_literal(&mut sql, value);
        }
        sql.push_str(", URL_COMPATIBILITY_MODE true");
        #[cfg(feature = "test-fakes")]
        if let Some(endpoint) = &access.endpoint {
            sql.push_str(", ENDPOINT ");
            append_literal(&mut sql, endpoint);
            sql.push_str(", USE_SSL false, URL_STYLE 'path'");
        }
        sql.push(')');
        connection.execute(&sql, "temporary S3 credentials")?;
    }
    Ok(())
}

/// The statements that open a source are kurama's own, so what the engine refuses
/// in one is not the person's SQL. Where a CSV was given options, they are named
/// with what each of them takes.
fn name_csv_options(error: DataError, source: &DataSource) -> DataError {
    if !matches!(
        error,
        DataError::Sql(_) | DataError::Refused(_) | DataError::BrokenRow
    ) {
        return error;
    }
    let types: Vec<_> = source
        .types
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let types = types.join(", ");
    let texts = [
        ("delimiter", source.delimiter.as_deref(), "at most 4 bytes"),
        (
            "comment",
            source.comment.as_deref(),
            "one ASCII character that is not in the delimiter, or empty",
        ),
        (
            "date format",
            source.date_format.as_deref(),
            "codes such as %d/%m/%Y",
        ),
        (
            "timestamp format",
            source.timestamp_format.as_deref(),
            "codes such as %d/%m/%Y %H:%M:%S",
        ),
        (
            "types",
            (!types.is_empty()).then_some(types.as_str()),
            "a column of the file and a DuckDB type, such as amount=DECIMAL(18,2)",
        ),
    ];
    let header = source.header.map(|header| format!("header {header}"));
    let texts = texts
        .into_iter()
        .filter_map(|(name, value, takes)| Some(format!("{name} {:?} ({takes})", value?)));
    let options: Vec<_> = header.into_iter().chain(texts).collect();
    if options.is_empty() || source.format != Some(DataFormat::Csv) {
        return DataError::Refused("source schema");
    }
    InvalidInput::CsvOptions {
        source_name: source.name.clone(),
        options: options.join(", "),
    }
    .into()
}

#[cfg(test)]
#[path = "duckdb_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine_types_tests.rs"]
mod engine_types_tests;

#[cfg(test)]
#[path = "refusal_tests.rs"]
mod refusal_tests;

#[cfg(all(test, feature = "test-fakes"))]
#[path = "s3_errors_tests.rs"]
mod s3_errors_tests;
