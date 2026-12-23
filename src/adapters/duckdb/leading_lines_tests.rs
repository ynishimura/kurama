//! What the pinned engine leaves out of a CSV file, and what kurama says
//! about it.
use super::super::{Analysis, ScannedColumns, execute};
use super::*;
use crate::domain::types::dataset::{DataArgs, DataResult};
use flate2::{Compression, write::GzEncoder};
use std::{io::Write, sync::Arc};

const WHOLE: &str = "id,amount\n1,10\n2,20\n";
const TITLED: &str = "SYNTHETIC title\nid,amount\n3,30\n4,40\n";
const TITLED_TWICE: &str = "SYNTHETIC title\n\nid,amount\n5,50\n6,60\n";

/// CSV files with the leading lines the engine leaves out of each and the rows
/// it reads, which are the last lines of the file.
const FILES: [(&str, &str, u64, usize); 17] = [
    ("whole", "id,amount\n3,30\n4,40\n", 0, 2),
    ("title", TITLED, 1, 2),
    ("two titles", TITLED_TWICE, 2, 2),
    (
        "quoted title",
        "\"My, title\"\nid,amount\n3,30\n4,40\n",
        1,
        2,
    ),
    ("blank line", "\nid,amount\n3,30\n4,40\n", 1, 2),
    ("blank lines", "\n\nid,amount\n3,30\n4,40\n", 2, 2),
    (
        "comment",
        "# exported\n\"id\",\"amount\"\n\"3\",\"30\"\n\"4\",\"40\"\n",
        1,
        2,
    ),
    ("BOM", "\u{feff}id,amount\n3,30\n4,40\n", 0, 2),
    (
        "BOM and title",
        "\u{feff}SYNTHETIC title\nid,amount\n3,30\n4,40\n",
        1,
        2,
    ),
    ("CRLF", "id,amount\r\n3,30\r\n4,40\r\n", 0, 2),
    (
        "CRLF and title",
        "SYNTHETIC title\r\nid,amount\r\n3,30\r\n4,40\r\n",
        1,
        2,
    ),
    ("semicolon", "id;amount\n3;30\n4;40\n", 0, 2),
    ("one line", "id,amount\n", 0, 0),
    ("short row", "id,amount\n3\n4,40\n5,50\n", 0, 3),
    ("long row", "id,amount\n3,30,x\n4,40\n5,50\n", 0, 3),
    ("short first row", "3\n4,40\n5,50\n", 1, 2),
    ("short header", "id\n3,30\n4,40\n", 1, 2),
];

/// Files of the source `data`, and a second source beside it.
struct Lake {
    directory: tempfile::TempDir,
    extension: &'static str,
    analysis: Analysis,
}

impl Lake {
    fn of(texts: &[&str]) -> Self {
        Self::packed("csv", texts)
    }

    fn packed(extension: &'static str, texts: &[&str]) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut lake = Self {
            directory,
            extension,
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
            let path = format!("{name}-{index:03}.{}", self.extension);
            let path = self.directory.path().join(path);
            if self.extension == "csv" {
                std::fs::write(&path, text).unwrap();
            } else {
                let file = std::fs::File::create(&path).unwrap();
                let mut file = GzEncoder::new(file, Compression::default());
                file.write_all(text.as_bytes()).unwrap();
                file.finish().unwrap();
            }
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

/// The last `rows` lines of a file, without quotes and byte order mark and with a comma.
fn last_lines(text: &str, rows: usize) -> Vec<String> {
    let text = text.replace(['"', '\r', '\u{feff}'], "").replace(';', ",");
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    lines[lines.len() - rows..].to_vec()
}

/// Every file, alone and beside one that fits, is read whole but for the lines
/// that are counted, or not at all.
#[test]
fn data_leading_lines_are_the_only_ones_missing_from_a_result() {
    let unlike = [
        "short row last",
        "long row last",
        "short first row last",
        "short first row first",
        "short header last",
        "short header first",
    ];
    for (header, delimiter, not_read) in [
        (None, None, &unlike[..]),
        (
            None,
            Some(","),
            &[
                "semicolon last",
                "semicolon first",
                "short row alone",
                "short row last",
                "short row first",
                "long row alone",
                "long row last",
                "long row first",
            ],
        ),
        (Some(true), None, &unlike[..2]),
        (Some(false), None, &unlike[..2]),
    ] {
        for extension in ["csv", "csv.gz"] {
            let mut refused = Vec::new();
            for (name, text, leading, rows) in FILES {
                // Told that there is no header, it reads that line as well.
                let headers = usize::from(header == Some(false));
                let own = last_lines(text, rows + headers);
                let whole = last_lines(WHOLE, 2 + headers);
                for (place, files, expected) in [
                    ("alone", vec![text], own.clone()),
                    (
                        "last",
                        vec![WHOLE, text],
                        [whole.clone(), own.clone()].concat(),
                    ),
                    ("first", vec![text, WHOLE], [own, whole].concat()),
                ] {
                    let run = format!("{header:?} {delimiter:?} {extension} {name} {place}");
                    let given = header.is_some() || delimiter.is_some();
                    let lake = Lake::packed(extension, &files).format(header, delimiter);
                    match lake.query("SELECT * FROM data") {
                        Ok((result, skipped)) => {
                            let cell = |cell: &Value| cell.as_str().unwrap_or_default().to_owned();
                            let line = |row: &Vec<Value>| {
                                let row = row.iter().map(cell).collect::<Vec<_>>().join(",");
                                row.replace(';', ",")
                            };
                            let read: Vec<_> = result.rows.iter().map(line).collect();
                            assert_eq!(read, expected, "{run}");
                            let counted = (leading > 0).then_some(leading);
                            assert_eq!(skipped, [counted], "{run}");
                            assert!(!given || leading == 0, "{run}");
                        }
                        Err(DataError::LeadingLines { .. }) => {
                            assert!(given && leading > 0, "{run}");
                        }
                        Err(_) => refused.push(format!("{name} {place}")),
                    }
                }
            }
            assert_eq!(refused, not_read, "{header:?} {delimiter:?} {extension}");
        }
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

/// Files that lose different numbers of lines are read each in its own way,
/// which would make NULL of a column that one of them lacks.
#[test]
fn data_leading_lines_need_the_same_columns_where_the_files_differ() {
    let turned = "amount,id\n50,5\n";
    let more = "id,amount,note\n5,50,late\n";
    for texts in [[TITLED, turned], [turned, TITLED]] {
        let (result, skipped) = Lake::of(&texts).query(TOTAL).unwrap();
        assert_eq!(result.rows, [["3", "120"]], "{texts:?}");
        assert_eq!(skipped, [Some(1)], "{texts:?}");
    }
    for texts in [[TITLED, more], [more, TITLED], [TITLED, ""], ["", TITLED]] {
        let answer = Lake::of(&texts).query(TOTAL);
        let refused = matches!(answer, Err(DataError::DifferentColumns { .. }));
        assert!(refused, "{texts:?}: {:?}", answer.err());
    }
    // The source asks for the NULLs, and for the type of a column that is not
    // in every file.
    let mut lake = Lake::of(&[TITLED, more]);
    lake.analysis.sources[0].union_by_name = true;
    lake.analysis.sources[0].types = [("note".into(), "VARCHAR".into())].into();
    let (result, skipped) = lake
        .query("SELECT count(*), sum(amount), count(note) FROM data")
        .unwrap();
    assert_eq!(result.rows, [["3", "120", "1"]]);
    assert_eq!(skipped, [Some(1)]);
}

/// The question is asked with the format the file is read with: as one column,
/// the title fits.
#[test]
fn data_leading_lines_are_those_of_the_format_given() {
    let text = "SYNTHETIC title\nid;amount\n3;30\n4;40\n";
    for (delimiter, answer) in [
        (None, Some((2, Some(1)))),
        (Some(";"), None),
        (Some(","), Some((3, None))),
    ] {
        let lake = Lake::of(&[text]).format(None, delimiter);
        let read = lake.query("SELECT * FROM data").ok();
        let read = read.map(|(result, skipped)| (result.row_count, skipped[0]));
        assert_eq!(read, answer, "{delimiter:?}");
    }
}

/// DuckDB says nothing about an empty file where a header is given.
#[test]
fn data_leading_lines_are_none_in_an_empty_file() {
    for (header, texts, rows) in [
        (None, vec![""], 0),
        (Some(true), vec![""], 0),
        (Some(true), vec![WHOLE, ""], 2),
    ] {
        let lake = Lake::of(&texts).format(header, None);
        let (result, skipped) = lake.query("SELECT * FROM data").unwrap();
        assert_eq!((result.row_count, skipped), (rows, vec![None]), "{texts:?}");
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
    // The twelfth file is opened to settle the columns only where the first
    // ones differ.
    let mut texts = vec![WHOLE; 12];
    texts[11] = TITLED;
    let late = texts.clone();
    texts[0] = TITLED_TWICE;
    for (request, last, both, first) in [
        (whole, Some(1), Some(3), Some(1)),
        (described, None, Some(3), Some(1)),
        (previewed, None, Some(3), Some(1)),
        (listed, None, None, None),
        (explained, None, None, None),
    ] {
        let operation = request.operation();
        for (texts, lines) in [(&late, last), (&texts, both)] {
            let (_, skipped) = Lake::of(texts).ask(request.clone()).unwrap();
            assert_eq!(skipped, [lines], "{operation:?}");
        }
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
