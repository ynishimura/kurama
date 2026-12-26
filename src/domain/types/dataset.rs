//! File-analysis inputs, bounded results and errors; no engine or I/O operations.
use super::cell_value::CellValue;
pub use super::dataset_error::{DataError, InvalidInput, ScanContext};
pub use super::dataset_output::{
    DataKind, DataMeta, DataOutput, DataPayload, EngineInfo, ExportInfo, NextAction, ParquetColumn,
    ParquetSummary, RegionSource,
};
use super::plain_name::PlainName;
pub use super::sql_fault::{SqlFault, SqlFaultKind, SqlPosition};
use super::table_name::TableName;
use crate::domain::functions::found_file::is_pattern;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataSource {
    pub name: String,
    /// A second name of the table: the own one of a file given by its path.
    #[serde(skip)]
    pub alias: Option<String>,
    pub path: String,
    pub format: Option<DataFormat>,
    #[serde(default)]
    pub types: BTreeMap<String, String>,
    pub header: Option<bool>,
    pub delimiter: Option<String>,
    /// The character that begins a comment in a CSV; empty for a file without
    /// comments. Left out, the engine guesses.
    pub comment: Option<String>,
    pub date_format: Option<String>,
    pub timestamp_format: Option<String>,
    #[serde(default)]
    pub union_by_name: bool,
    #[serde(default)]
    pub hive_partitioning: bool,
    /// Leading lines of its first CSV file that are missing from the result,
    /// because they do not fit the columns; absent when there are none. Its other
    /// files may lose lines too.
    // Not configured, and yet in the schema of a result.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    #[schemars(!skip_deserializing)]
    pub skipped_lines: Option<u64>,
    /// The character that begins a comment in its first CSV file, where `comment`
    /// is not set and the engine guessed one: rows can be missing and values cut.
    /// Its other files may have comments too.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    #[schemars(!skip_deserializing)]
    pub guessed_comment: Option<String>,
    /// How the dates of its first CSV file are read, where `date_format` is not
    /// set and they are dates too with day and month exchanged. Its other files
    /// can have another order.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    #[schemars(!skip_deserializing)]
    pub guessed_date_format: Option<String>,
    /// The same for `timestamp_format`.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    #[schemars(!skip_deserializing)]
    pub guessed_timestamp_format: Option<String>,
    /// How many files there are where the first one is not read whole.
    #[serde(skip)]
    pub file_count: usize,
    /// The columns of a SQLite file, each as `table.column`, that hold values of
    /// several types and are read as text; of the tables the request reads.
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    #[schemars(!skip_deserializing)]
    pub mixed_columns: Vec<String>,
    /// The tables of a SQLite file, once it is open.
    #[serde(skip)]
    pub tables: Vec<String>,
}

/// Published on both the effective limits and the request that can set them.
/// `tests/architecture/` checks the rule itself against the table in
/// `docs/development/data.md`.
const SOURCE_BYTES: &str = "Total size of the objects a request reads end to end. Object size is not transfer: it bounds a CSV, JSONL or SQLite scan, and a Parquet one only when the request reads every column (`summary`, or `preview` without `columns`). It never bounds tables/describe, and explain only on SQLite, whose rows are copied first.";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DataFormat {
    Csv,
    Parquet,
    Jsonl,
    Sqlite,
}

/// The table that a file given by its path is.
pub const AD_HOC_TABLE: &str = "data";

/// `path` without its extension, and the format that one names in any case.
fn split_extension(path: &str) -> Option<(&str, DataFormat)> {
    let lower = path.to_ascii_lowercase();
    [
        (".parquet", DataFormat::Parquet),
        (".csv", DataFormat::Csv),
        (".csv.gz", DataFormat::Csv),
        (".jsonl", DataFormat::Jsonl),
        (".jsonl.gz", DataFormat::Jsonl),
        (".ndjson", DataFormat::Jsonl),
        (".ndjson.gz", DataFormat::Jsonl),
        (".db", DataFormat::Sqlite),
        (".sqlite", DataFormat::Sqlite),
        (".sqlite3", DataFormat::Sqlite),
    ]
    .into_iter()
    .find(|(extension, _)| lower.ends_with(extension))
    .map(|(extension, format)| (&path[..path.len() - extension.len()], format))
}

/// What the one file at `path` is called besides `AD_HOC_TABLE`: its name without
/// the extension. `None` for a pattern, which can be several files, and for a SQLite
/// file with a name that the engine has for a schema of its own.
pub fn own_table_name(path: &str) -> Option<&str> {
    let (stem, format) = split_extension(path)?;
    let name = stem.rsplit('/').next()?;
    let is_taken = name.eq_ignore_ascii_case(AD_HOC_TABLE)
        || (format == DataFormat::Sqlite && is_engine_schema(name));
    (!is_pattern(path) && !name.is_empty() && !is_taken).then_some(name)
}

/// Whether the engine reads `name` before a table as something other than a
/// SQLite file: its own catalogs and schemas.
pub fn is_engine_schema(name: &str) -> bool {
    [
        "main",
        "memory",
        "temp",
        "system",
        "information_schema",
        "pg_catalog",
    ]
    .iter()
    .any(|known| name.eq_ignore_ascii_case(known))
}

impl DataFormat {
    /// The format a path's extension names, case-insensitively; `None` for
    /// one `kurama data` does not read.
    pub fn from_path(path: &str) -> Option<Self> {
        split_extension(path).map(|(_, format)| format)
    }

    /// Whether a scan has to read the object end to end. A row format has no
    /// footer to read and no column ranges to skip, so its object size is its
    /// transfer; Parquet's is not. A SQLite file counts whole, whichever of its
    /// tables is read.
    pub fn reads_whole_object(self) -> bool {
        match self {
            Self::Csv | Self::Jsonl | Self::Sqlite => true,
            Self::Parquet => false,
        }
    }
}

impl DataSource {
    /// Every table the statement can read of it.
    pub fn table_names(&self) -> Vec<TableName> {
        if self.format == Some(DataFormat::Sqlite) {
            let table = |name: &String| TableName {
                sqlite_file: Some(self.name.clone()),
                name: name.clone(),
            };
            return self.tables.iter().map(table).collect();
        }
        let names = [&self.name].into_iter().chain(&self.alias);
        names.map(|name| name.as_str().into()).collect()
    }

    pub fn inferred_format(&self) -> Result<DataFormat, DataError> {
        if let Some(format) = self.format {
            return Ok(format);
        }
        DataFormat::from_path(&self.path)
            .ok_or_else(|| DataError::Invalid(InvalidInput::unsupported_format(&self.path)))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct DataLimits {
    #[schemars(regex(pattern = r"^0*[1-9][0-9]*\s*([kKmMgGtT][iI]?[bB]|[bB])\s*$"))]
    #[schemars(
        description = "Size with a unit; the integer component must be in 1..=18446744073709551615 (u64). The pattern checks syntax; runtime validation enforces the numeric bound."
    )]
    pub memory_limit: String,
    #[schemars(range(min = 1))]
    pub threads: u32,
    #[schemars(range(min = 1))]
    pub query_timeout_secs: u64,
    #[schemars(range(min = 1))]
    pub max_rows: usize,
    #[schemars(range(min = 2))]
    pub max_result_bytes: usize,
    #[schemars(regex(pattern = r"^0*[1-9][0-9]*\s*([kKmMgGtT][iI]?[bB]|[bB])\s*$"))]
    #[schemars(
        description = "Size with a unit; the integer component must be in 1..=18446744073709551615 (u64). The pattern checks syntax; runtime validation enforces the numeric bound."
    )]
    pub max_temp_directory_size: String,
    pub allow_spill: bool,
    #[schemars(range(min = 1))]
    pub max_source_objects: usize,
    #[schemars(range(min = 1))]
    #[schemars(
        description = SOURCE_BYTES
    )]
    pub max_source_bytes: u64,
}
impl Default for DataLimits {
    fn default() -> Self {
        Self {
            memory_limit: "1GB".into(),
            threads: 2,
            query_timeout_secs: 60,
            max_rows: 1000,
            max_result_bytes: 8 * 1024 * 1024,
            max_temp_directory_size: "10GB".into(),
            allow_spill: true,
            max_source_objects: 1000,
            max_source_bytes: 10 * 1024 * 1024 * 1024,
        }
    }
}
impl DataLimits {
    pub fn validate(&self) -> Result<(), DataError> {
        if self.threads == 0
            || self.query_timeout_secs == 0
            || self.max_rows == 0
            || self.max_result_bytes < 2
            || self.max_source_objects == 0
            || self.max_source_bytes == 0
        {
            return Err(DataError::Invalid(InvalidInput::PositiveLimits));
        }
        for value in [&self.memory_limit, &self.max_temp_directory_size] {
            let split = value
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(value.len());
            if value[..split].parse::<u64>().ok().is_none_or(|v| v == 0)
                || !matches!(
                    value[split..].trim().to_ascii_uppercase().as_str(),
                    "B" | "KB" | "MB" | "GB" | "TB" | "KIB" | "MIB" | "GIB" | "TIB"
                )
            {
                return Err(DataError::Invalid(InvalidInput::InvalidMemorySize));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DataOperation {
    Tables,
    Describe,
    Preview,
    Summary,
    Query,
    Explain,
    Export,
}

impl DataOperation {
    /// Whether the operation reads the rows of an object, rather than the
    /// catalog or a footer. Object size bounds only the first kind.
    pub fn scans_input(self) -> bool {
        match self {
            Self::Tables | Self::Describe | Self::Explain => false,
            Self::Preview | Self::Summary | Self::Query | Self::Export => true,
        }
    }
    pub const REQUESTS: [Self; 5] = [
        Self::Tables,
        Self::Describe,
        Self::Preview,
        Self::Summary,
        Self::Query,
    ];
    pub const RESULTS: [Self; 7] = [
        Self::Tables,
        Self::Describe,
        Self::Preview,
        Self::Summary,
        Self::Query,
        Self::Explain,
        Self::Export,
    ];
}

// SQL and request values intentionally do not implement Debug.
#[derive(Clone, Deserialize, JsonSchema)]
#[serde(
    tag = "operation",
    content = "args",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum DataRequest {
    Tables(DataArgs),
    Describe(DataArgs),
    Preview(DataArgs),
    Summary(DataArgs),
    Query(DataArgs),
    /// The columns of every table at once, which a screen asks for: each request
    /// opens all the files, so one for each table would open them that often.
    #[serde(skip)]
    Columns(DataArgs),
}

#[derive(Clone, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataArgs {
    #[serde(default)]
    pub from: Vec<String>,
    pub aws_profile: Option<String>,
    pub s3_source: Option<String>,
    pub region: Option<String>,
    pub table: Option<String>,
    #[serde(default)]
    pub columns: Vec<String>,
    pub sql: Option<String>,
    pub file: Option<String>,
    #[serde(default)]
    pub explain: bool,
    pub export: Option<String>,
    #[serde(default)]
    pub types: BTreeMap<String, String>,
    pub delimiter: Option<String>,
    /// The character that begins a comment in a CSV; empty for a file without
    /// comments. Left out, the engine guesses.
    pub comment: Option<String>,
    pub header: Option<bool>,
    pub date_format: Option<String>,
    pub timestamp_format: Option<String>,
    #[schemars(regex(pattern = r"^0*[1-9][0-9]*\s*([kKmMgGtT][iI]?[bB]|[bB])\s*$"))]
    #[schemars(
        description = "Size with a unit; the integer component must be in 1..=18446744073709551615 (u64). The pattern checks syntax; runtime validation enforces the numeric bound."
    )]
    pub memory_limit: Option<String>,
    #[schemars(range(min = 1))]
    pub threads: Option<u32>,
    #[schemars(range(min = 1))]
    pub query_timeout_secs: Option<u64>,
    #[schemars(range(min = 1))]
    pub max_rows: Option<usize>,
    #[schemars(range(min = 2))]
    pub max_result_bytes: Option<usize>,
    #[schemars(regex(pattern = r"^0*[1-9][0-9]*\s*([kKmMgGtT][iI]?[bB]|[bB])\s*$"))]
    #[schemars(
        description = "Size with a unit; the integer component must be in 1..=18446744073709551615 (u64). The pattern checks syntax; runtime validation enforces the numeric bound."
    )]
    pub max_temp_directory_size: Option<String>,
    pub allow_spill: Option<bool>,
    #[schemars(range(min = 1))]
    pub max_source_objects: Option<usize>,
    #[schemars(range(min = 1))]
    #[schemars(
        description = SOURCE_BYTES
    )]
    pub max_source_bytes: Option<u64>,
}

impl DataRequest {
    pub fn args(&self) -> &DataArgs {
        match self {
            Self::Tables(a)
            | Self::Describe(a)
            | Self::Preview(a)
            | Self::Summary(a)
            | Self::Query(a)
            | Self::Columns(a) => a,
        }
    }
    pub fn operation(&self) -> DataOperation {
        match self {
            Self::Tables(_) => DataOperation::Tables,
            Self::Describe(_) | Self::Columns(_) => DataOperation::Describe,
            Self::Preview(_) => DataOperation::Preview,
            Self::Summary(_) => DataOperation::Summary,
            Self::Query(a) if a.export.is_some() => DataOperation::Export,
            Self::Query(a) if a.explain => DataOperation::Explain,
            Self::Query(_) => DataOperation::Query,
        }
    }
    /// Whether this request is known to read every column of every row.
    ///
    /// `SUMMARIZE` computes statistics for all of them and an unprojected
    /// preview selects all of them, so a columnar format saves nothing and its
    /// object size is its transfer. Arbitrary SQL is not assumed to: refusing
    /// it for size would refuse `count(*)`, which reads statistics only.
    pub fn reads_every_column(&self) -> bool {
        match self {
            Self::Summary(_) => true,
            Self::Preview(args) => args.columns.is_empty(),
            Self::Tables(_) | Self::Describe(_) | Self::Query(_) | Self::Columns(_) => false,
        }
    }

    /// Whether `max_source_bytes` bounds a source of `format` for this
    /// request. Object size stands in for transfer only where the whole
    /// object is read; `docs/development/data.md` publishes this as a table,
    /// and `tests/architecture/` checks the table against this function.
    pub fn spends_byte_budget(&self, format: DataFormat) -> bool {
        let operation = self.operation();
        // Its rows are in the session before there is a plan.
        let is_copied = format == DataFormat::Sqlite && operation == DataOperation::Explain;
        let is_scanned = format.reads_whole_object() || self.reads_every_column();
        is_copied || operation.scans_input() && is_scanned
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let a = self.args();
        let query = matches!(self, Self::Query(_));
        if query && (a.sql.is_some() == a.file.is_some()) {
            return Err(DataError::Invalid(InvalidInput::QuerySqlRequired));
        }
        if !query && (a.sql.is_some() || a.file.is_some() || a.explain || a.export.is_some()) {
            return Err(DataError::Invalid(InvalidInput::QueryOptionsOnly));
        }
        if a.explain && a.export.is_some() {
            return Err(DataError::Invalid(InvalidInput::ExplainExportConflict));
        }
        if !matches!(self, Self::Preview(_)) && !a.columns.is_empty() {
            return Err(DataError::Invalid(InvalidInput::PreviewColumnsOnly));
        }
        if (query || matches!(self, Self::Tables(_))) && a.table.is_some() {
            return Err(DataError::Invalid(InvalidInput::UnexpectedTable));
        }
        if a.aws_profile.is_some() && a.s3_source.is_some() {
            return Err(DataError::Invalid(InvalidInput::CredentialSourceConflict));
        }
        Ok(())
    }

    /// The table of a describe, a preview or a summary, in any case of its letters: as
    /// `--tables` lists it, or in quotes as an error has it, which is never two tables.
    /// An omitted one is the only one there is. The tables of a SQLite file are
    /// known once it is open.
    pub fn selected_table(&self, sources: &[DataSource]) -> Result<Option<TableName>, DataError> {
        let (Self::Describe(a) | Self::Preview(a) | Self::Summary(a)) = self else {
            return Ok(None);
        };
        let tables: Vec<_> = sources.iter().flat_map(DataSource::table_names).collect();
        let Some(wanted) = &a.table else {
            return match (tables.as_slice(), sources) {
                // Its second name is the same table.
                ([table], _) | ([table, _], [DataSource { alias: Some(_), .. }]) => {
                    Ok(Some(table.clone()))
                }
                _ => Err(InvalidInput::TableRequired.into()),
            };
        };
        let is_wanted = |table: &TableName| {
            let names = [table.to_string(), table.sql()];
            names.iter().any(|name| name.eq_ignore_ascii_case(wanted))
        };
        let found: Vec<_> = tables.iter().filter(|table| is_wanted(table)).collect();
        match found[..] {
            [table] => Ok(Some(table.clone())),
            [] => {
                let written = PlainName::of(&[wanted]);
                Err(SqlFault::unknown_table(wanted, written, None, &tables).into())
            }
            _ => {
                let names: Vec<_> = found.into_iter().map(TableName::sql).collect();
                Err(InvalidInput::AmbiguousTable(names.join(" or ")).into())
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct InputFile {
    pub source: String,
    pub uri: String,
    pub size: u64,
    pub etag: Option<String>,
    pub version_id: Option<String>,
    pub modified: Option<String>,
}
#[derive(Serialize, JsonSchema)]
pub struct DataColumn {
    pub name: String,
    pub data_type: String,
}
#[derive(Serialize, JsonSchema)]
pub struct DataResult {
    pub columns: Vec<DataColumn>,
    /// A number is a JSON number with every digit the engine gave; a list, a
    /// struct or a map is its JSON in a string.
    pub rows: Vec<Vec<CellValue>>,
    pub row_count: usize,
    pub truncated: bool,
    pub stop_reason: Option<String>,
    pub result_bytes: usize,
}

pub fn sql_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}
pub fn sql_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

#[cfg(test)]
#[path = "dataset_tests.rs"]
mod tests;
