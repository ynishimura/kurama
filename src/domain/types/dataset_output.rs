//! Serializable analysis output contract, shared by execution and schema discovery.
use super::dataset::{DataLimits, DataOperation, DataResult, DataSource, InputFile};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DataKind {
    Data,
}

#[derive(Serialize, JsonSchema)]
pub struct DataOutput {
    #[schemars(range(min = 1, max = 1))]
    pub schema_version: u8,
    pub kind: DataKind,
    pub operation: DataOperation,
    pub target: String,
    pub meta: DataMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dry_run: Option<bool>,
    #[serde(flatten)]
    pub payload: Option<DataPayload>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

#[derive(Serialize, JsonSchema)]
pub struct DataPayload {
    #[serde(flatten)]
    pub result: Option<DataResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export: Option<ExportInfo>,
    /// Present only when `describe` read Parquet footers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parquet: Option<ParquetSummary>,
    pub engine: EngineInfo,
}

/// What a Parquet input costs to read, aggregated over the objects whose
/// footer was read: a logical schema does not say whether a column is a
/// gigabyte of text or whether a filter on it can skip row groups.
#[derive(Serialize, JsonSchema)]
pub struct ParquetSummary {
    /// Objects whose footer was read.
    pub files: usize,
    /// Objects left unread because the footer bound was reached.
    pub files_omitted: usize,
    /// Columns left out of `columns` because the column bound was reached.
    /// The advice below is derived from what was read, so a non-zero count
    /// says the advice covers part of the schema.
    pub columns_omitted: usize,
    pub row_groups: u64,
    /// The largest row-group count in any one of those objects.
    pub max_row_groups_per_file: u64,
    pub rows: u64,
    pub columns: Vec<ParquetColumn>,
}

#[derive(Serialize, JsonSchema)]
pub struct ParquetColumn {
    /// The column's path in the Parquet schema; a nested field is dotted.
    pub name: String,
    /// The Parquet physical type. The logical type is in the describe rows.
    pub physical_type: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
    /// Whether any row group carries min/max statistics for the column. A
    /// column without them is read whole whatever the query filters on.
    pub has_statistics: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct ExportInfo {
    pub path: String,
    pub bytes: u64,
}

#[derive(Serialize, JsonSchema)]
pub struct EngineInfo {
    pub name: String,
    pub version: String,
}

#[derive(Serialize, JsonSchema)]
pub struct NextAction {
    pub kind: DataKind,
    pub operation: DataOperation,
    pub message: String,
}

/// Where `meta.region` came from.
#[derive(Serialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegionSource {
    /// `--region`, the workspace, `[s3.*]` or a regional URL named it; it is
    /// used as it is and never corrected.
    Named,
    /// The AWS profile's region: where the first request is signed, not yet
    /// confirmed as where a bucket lives (a dry run stops here).
    Profile,
    /// Where S3 answered for each bucket read.
    Bucket,
}

#[derive(Serialize, JsonSchema)]
pub struct DataMeta {
    pub limits: DataLimits,
    pub aws_profile: Option<String>,
    pub region: Option<String>,
    /// Whether `region` is where the buckets were read or only where the
    /// first request is signed; null when no S3 input needs a region.
    pub region_source: Option<RegionSource>,
    pub sources: Vec<DataSource>,
    pub consistency: String,
    pub bytes_transferred: Option<u64>,
    pub request_count: Option<u64>,
    pub next_actions: Vec<NextAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<InputFile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs_omitted: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_at: Option<String>,
    pub returned_rows: Option<usize>,
    pub returned_result_bytes: Option<usize>,
}

impl DataMeta {
    /// How many leading lines of which source are missing from the result.
    pub fn lines_not_read(&self) -> Option<String> {
        let of_source = |source: &DataSource| {
            let (count, name) = (source.skipped_lines?, &source.name);
            let lines = if count == 1 { "line" } else { "lines" };
            Some(match source.file_count {
                1 => format!("{count} leading {lines} of {name} not read"),
                files => format!(
                    "{count} leading {lines} of the first of {files} files of {name} not read, and the others may lose lines too"
                ),
            })
        };
        self.join_notes(of_source)
    }

    /// What the engine took for the start of a comment in which source.
    pub fn guessed_comments(&self) -> Option<String> {
        let of_source = |source: &DataSource| {
            let (comment, name) = (source.guessed_comment.as_ref()?, &source.name);
            let place = match source.file_count {
                1 => name.clone(),
                files => format!("the first of {files} files of {name}, and perhaps in the others"),
            };
            Some(format!(
                "\"{comment}\" begins a comment in {place}: rows can be missing and values cut"
            ))
        };
        self.join_notes(of_source)
    }

    /// Whose dates are read in one of the orders that they fit.
    pub fn guessed_dates(&self) -> Option<String> {
        let of_source = |source: &DataSource| {
            let formats = [
                &source.guessed_date_format,
                &source.guessed_timestamp_format,
            ];
            let formats: Vec<_> = formats.into_iter().flatten().map(String::as_str).collect();
            let (formats, name) = (formats.join(" and "), &source.name);
            let place = match source.file_count {
                1 => name.clone(),
                files => format!("the first of {files} files of {name}"),
            };
            (!formats.is_empty()).then(|| {
                format!("the dates of {place} are read as {formats}, and could be in another order")
            })
        };
        self.join_notes(of_source)
    }

    /// Which columns of a SQLite file are text for want of one type.
    pub fn mixed_columns(&self) -> Option<String> {
        let of_source = |source: &DataSource| {
            let named = |column: &String| format!("{}.{column}", source.name);
            let columns: Vec<_> = source.mixed_columns.iter().map(named).collect();
            let hold = if columns.len() == 1 { "holds" } else { "hold" };
            let are = if columns.len() == 1 { "is" } else { "are" };
            (!columns.is_empty()).then(|| {
                let columns = columns.join(", ");
                format!("{columns} {hold} values of several types and {are} read as text")
            })
        };
        self.join_notes(of_source)
    }

    fn join_notes(&self, of_source: impl Fn(&DataSource) -> Option<String>) -> Option<String> {
        let notes: Vec<_> = self.sources.iter().filter_map(of_source).collect();
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    pub fn planned(
        sources: Vec<DataSource>,
        limits: DataLimits,
        aws_profile: Option<String>,
        region: Option<String>,
    ) -> Self {
        Self {
            sources,
            limits,
            aws_profile,
            region,
            region_source: None,
            consistency: "best_effort".into(),
            bytes_transferred: None,
            request_count: None,
            next_actions: vec![],
            input_count: None,
            input_bytes: None,
            inputs: None,
            inputs_omitted: None,
            observed_at: None,
            returned_rows: None,
            returned_result_bytes: None,
        }
    }
}
