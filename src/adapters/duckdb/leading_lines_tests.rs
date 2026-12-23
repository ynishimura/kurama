//! What the pinned engine leaves out of a CSV file, and what kurama says
//! about it.
use super::super::{Analysis, ScannedColumns, execute};
use super::*;
use crate::domain::types::dataset::{DataArgs, DataResult};
use std::sync::Arc;

const WHOLE: &str = "id,amount\n1,10\n2,20\n";
const TITLED: &str = "SYNTHETIC title\nid,amount\n3,30\n4,40\n";
const TITLED_TWICE: &str = "SYNTHETIC title\n\nid,amount\n5,50\n6,60\n";

/// Files of the source `data`, and a second source beside it.
struct Lake {
    directory: tempfile::TempDir,
    analysis: Analysis,
}

impl Lake {
    fn of(texts: &[&str]) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut lake = Self {
            directory,
            analysis: Analysis {
                sources: Vec::new(),
                files: Vec::new(),
                limits: DataLimits::default(),
                request: DataRequest::Tables(DataArgs::default()),
                s3: None,
            },
        };
        lake.add("data", texts);
        lake
    }

    fn add(&mut self, name: &str, texts: &[&str]) {
        for (index, text) in texts.iter().enumerate() {
            let path = self.directory.path().join(format!("{name}-{index:03}.csv"));
            std::fs::write(&path, text).unwrap();
            let file = crate::adapters::data_inputs::local_file(name, &path).unwrap();
            self.analysis.files.push(file);
        }
        let source = serde_json::json!({"name": name, "path": "unused", "format": "csv"});
        let source = serde_json::from_value(source).unwrap();
        self.analysis.sources.push(source);
    }

    fn format(mut self, header: Option<bool>, delimiter: Option<&str>) -> Self {
        self.analysis.sources[0].header = header;
        self.analysis.sources[0].delimiter = delimiter.map(Into::into);
        self
    }

    /// The result, and the lines not read of each source.
    fn ask(mut self, request: DataRequest) -> Result<(DataResult, Vec<Option<u64>>), DataError> {
        self.analysis.request = request;
        let done = execute(self.analysis, Arc::default(), &ScannedColumns::default())?;
        let skipped = done.sources.iter().map(|source| source.skipped_lines);
        Ok((done.result.result.unwrap(), skipped.collect()))
    }

    fn query(self, sql: &str) -> Result<(DataResult, Vec<Option<u64>>), DataError> {
        self.ask(DataRequest::Query(DataArgs {
            sql: Some(sql.into()),
            ..DataArgs::default()
        }))
    }
}

fn of_table(table: &str) -> DataArgs {
    DataArgs {
        table: Some(table.into()),
        ..DataArgs::default()
    }
}

const TOTAL: &str = "SELECT count(*), sum(amount) FROM data";

#[test]
fn data_leading_lines_are_counted_where_the_engine_leaves_them_out() {
    for (text, lines, total) in [
        (WHOLE, None, ["2", "30"]),
        (TITLED, Some(1), ["2", "70"]),
        (TITLED_TWICE, Some(2), ["2", "110"]),
    ] {
        let (result, skipped) = Lake::of(&[text]).query(TOTAL).unwrap();
        assert_eq!(result.rows, [total], "{text}");
        assert_eq!(skipped, [lines], "{text}");
    }
    // The first row is lost here, and a header that is too short.
    for text in ["1,10\n2,20,b\n3,30,c\n", "id,amount\n2,20,b\n3,30,c\n"] {
        let (result, skipped) = Lake::of(&[text]).query("SELECT * FROM data").unwrap();
        assert_eq!((result.row_count, skipped), (2, vec![Some(1)]), "{text}");
    }
}

/// The engine leaves the lines it skips in the first file out of a file that
/// fits as well, which nothing tells.
#[test]
fn data_leading_lines_of_one_file_take_no_row_from_the_others() {
    for texts in [
        [WHOLE, TITLED, TITLED_TWICE],
        [TITLED_TWICE, TITLED, WHOLE],
        [TITLED, WHOLE, TITLED_TWICE],
    ] {
        let (result, skipped) = Lake::of(&texts).query(TOTAL).unwrap();
        assert_eq!(result.rows, [["6", "210"]], "{texts:?}");
        assert_eq!(skipped, [Some(3)], "{texts:?}");
    }
}

/// Counting takes no more memory than reading the files does.
#[test]
fn data_leading_lines_are_counted_in_many_files_with_little_memory() {
    let mut texts = vec![WHOLE; 1000];
    texts[0] = TITLED;
    let mut lake = Lake::of(&texts);
    lake.analysis.limits.memory_limit = "100MB".into();
    let (result, skipped) = lake.query("SELECT count(*) FROM data").unwrap();
    assert_eq!(
        (result.rows, skipped),
        (vec![vec!["2000".into()]], vec![Some(1)])
    );
}

#[test]
fn data_leading_lines_fail_a_request_that_gives_the_format() {
    for (header, delimiter) in [
        (Some(true), None),
        (Some(false), None),
        (None, Some(",")),
        (Some(true), Some(",")),
    ] {
        for text in [TITLED, "1,10\n2,20,b\n3,30,c\n"] {
            for texts in [vec![text], vec![WHOLE, text]] {
                let answer = Lake::of(&texts).format(header, delimiter).query(TOTAL);
                let error = answer.err().map(|error| error.to_string());
                let error = error.unwrap_or_default();
                assert!(
                    error.starts_with("data operation failed during"),
                    "{header:?} {delimiter:?} {texts:?}: {error}"
                );
            }
        }
        let rows = if header == Some(false) { 3 } else { 2 };
        let whole = Lake::of(&[WHOLE]).format(header, delimiter);
        let (result, skipped) = whole.query("SELECT * FROM data").unwrap();
        assert_eq!((result.row_count, skipped), (rows, vec![None]));
    }
}

#[test]
fn data_leading_lines_are_counted_in_the_files_a_request_reads() {
    let whole = DataRequest::Summary(of_table("data"));
    let described = DataRequest::Describe(of_table("data"));
    let previewed = DataRequest::Preview(of_table("DATA"));
    let listed = DataRequest::Tables(DataArgs::default());
    let explained = DataRequest::Query(DataArgs {
        sql: Some(TOTAL.into()),
        explain: true,
        ..DataArgs::default()
    });
    // The twelfth file is not opened to settle the columns.
    let mut texts = vec![WHOLE; 12];
    texts[11] = TITLED;
    for (request, late, first) in [
        (whole, Some(1), Some(1)),
        (described, None, Some(1)),
        (previewed, None, Some(1)),
        (listed, None, None),
        (explained, None, None),
    ] {
        let operation = request.operation();
        let (_, skipped) = Lake::of(&texts).ask(request.clone()).unwrap();
        assert_eq!(skipped, [late], "{operation:?}");
        let mut lake = Lake::of(&[TITLED]);
        lake.add("other", &[TITLED]);
        let (_, skipped) = lake.ask(request).unwrap();
        assert_eq!(skipped, [first, None], "{operation:?}");
    }
}

#[test]
fn data_leading_lines_are_counted_in_the_sources_a_query_names() {
    for (sql, skipped) in [
        ("SELECT 1 FROM Data", [Some(1), None]),
        ("SELECT 1 FROM data, main.other", [Some(1), Some(1)]),
        (
            "WITH o AS (SELECT * FROM \"other\") SELECT 1 FROM o",
            [None, Some(1)],
        ),
        ("SELECT 'data' AS other", [None, None]),
    ] {
        let mut lake = Lake::of(&[TITLED]);
        lake.add("other", &[TITLED]);
        assert_eq!(lake.query(sql).unwrap().1, skipped, "{sql}");
    }
}
