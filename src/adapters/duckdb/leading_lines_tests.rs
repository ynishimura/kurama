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

/// The last `rows` lines of a file, without quotes and byte order mark and with
/// a comma.
fn last_lines(text: &str, rows: usize) -> Vec<String> {
    let text = text.replace(['"', '\r', '\u{feff}'], "").replace(';', ",");
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    lines[lines.len() - rows..].to_vec()
}

/// The rows of `result`, a line of text each.
fn read_lines(result: &DataResult) -> Vec<String> {
    let cell = |cell: &Value| cell.as_str().unwrap_or_default().to_owned();
    let line = |row: &Vec<Value>| row.iter().map(cell).collect::<Vec<_>>().join(",");
    let rows = result.rows.iter().map(line);
    rows.map(|row| row.replace(';', ",")).collect()
}

/// A file alone is read whole but for the lines that are counted, or not at
/// all.
#[test]
fn data_leading_lines_are_the_only_ones_missing_from_a_file() {
    let unlike = ["short row", "long row"];
    for (header, delimiter, not_read) in [
        (None, None, &unlike[..0]),
        (None, Some(","), &unlike),
        (Some(true), None, &unlike[..0]),
        (Some(false), None, &unlike[..0]),
    ] {
        for extension in ["csv", "csv.gz"] {
            let mut refused = Vec::new();
            for (name, text, leading, rows) in FILES {
                let run = format!("{header:?} {delimiter:?} {extension} {name}");
                let given = header.is_some() || delimiter.is_some();
                let lake = Lake::packed(extension, &[text]).format(header, delimiter);
                match lake.query("SELECT * FROM data") {
                    Ok((result, skipped)) => {
                        // Told that there is no header, it reads that line too.
                        let expected = last_lines(text, rows + usize::from(header == Some(false)));
                        assert_eq!(read_lines(&result), expected, "{run}");
                        assert_eq!(skipped, [(leading > 0).then_some(leading)], "{run}");
                        assert!(!given || leading == 0, "{run}");
                    }
                    Err(DataError::LeadingLines { .. }) => {
                        assert!(given && leading > 0, "{run}");
                    }
                    Err(_) => refused.push(name),
                }
            }
            assert_eq!(refused, not_read, "{header:?} {delimiter:?} {extension}");
        }
    }
}

/// In a glob the first file answers for all: as many lines of the others are
/// missing. Where it loses none, nothing is said.
#[test]
fn data_leading_lines_of_the_first_file_are_missing_from_each() {
    let mut unlike_the_first = Vec::new();
    for (name, text, leading, rows) in FILES {
        let lines = |text: &str| text.lines().count() as u64;
        let headers = lines(text) - leading - rows as u64;
        for (others, headers) in [
            ([WHOLE, WHOLE], headers + 2),
            ([text, WHOLE], headers * 2 + 1),
            ([text, text], headers * 3),
        ] {
            let files = [text, others[0], others[1]];
            let answer = Lake::of(&files).query("SELECT * FROM data");
            let Ok((result, skipped)) = answer else {
                assert_ne!(others, [text, text], "{name}");
                continue;
            };
            assert_eq!(skipped, [(leading > 0).then_some(leading * 3)], "{files:?}");
            let read = result.row_count as u64 + headers + leading * 3;
            if leading > 0 && read != files.map(lines).iter().sum::<u64>() {
                unlike_the_first.push(name);
            }
        }
        if let Ok((_, skipped)) = Lake::of(&[WHOLE, text]).query("SELECT * FROM data") {
            assert_eq!(skipped, [None], "{name}");
        }
    }
    // Its lines do not end as those of the file beside it: see the next test.
    assert_eq!(unlike_the_first, ["CRLF and title", "CRLF and title"]);
}

/// What the count does not know: a file whose header is not where the first one
/// has it is read in its own way.
#[test]
fn data_leading_lines_of_a_file_unlike_the_first_are_its_own() {
    for (other, missing) in [
        (TITLED_TWICE, 3),
        ("id,amount\n", 1),
        ("id;amount\n5;50\n", 1),
    ] {
        let (result, skipped) = Lake::of(&[TITLED, other])
            .query("SELECT * FROM data")
            .unwrap();
        let lines = (TITLED.lines().count() + other.lines().count()) as u64;
        assert_eq!(lines - result.row_count as u64 - 2, missing, "{other}");
        assert_eq!(skipped, [Some(2)], "{other}");
    }
}

/// A source that is read by name looks at each file by itself.
#[test]
fn data_leading_lines_of_files_read_by_name_are_not_counted() {
    for (texts, lines) in [(vec![TITLED, WHOLE], None), (vec![TITLED], Some(1))] {
        let mut lake = Lake::of(&texts);
        lake.analysis.sources[0].union_by_name = true;
        let (result, skipped) = lake.query("SELECT * FROM data").unwrap();
        assert_eq!((result.row_count, skipped), (texts.len() * 2, vec![lines]));
    }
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

#[test]
fn data_leading_lines_are_none_in_an_empty_file() {
    for (header, texts, rows, lines) in [
        (None, vec![""], 0, None),
        (Some(true), vec![""], 0, None),
        (Some(true), vec![WHOLE, ""], 2, None),
        (None, vec!["", TITLED], 2, None),
        (None, vec![TITLED, "", WHOLE], 3, Some(2)),
    ] {
        let lake = Lake::of(&texts).format(header, None);
        let (result, skipped) = lake.query("SELECT * FROM data").unwrap();
        assert_eq!(
            (result.row_count, skipped),
            (rows, vec![lines]),
            "{texts:?}"
        );
    }
}

#[test]
fn data_leading_lines_are_counted_where_a_request_reads_rows_or_columns() {
    let explained = DataArgs {
        sql: Some("SELECT * FROM data".into()),
        explain: true,
        ..DataArgs::default()
    };
    for (request, lines) in [
        (DataRequest::Summary(of_table("data")), Some(1)),
        (DataRequest::Describe(of_table("data")), Some(1)),
        (DataRequest::Preview(of_table("DATA")), Some(1)),
        (DataRequest::Tables(DataArgs::default()), None),
        (DataRequest::Query(explained), None),
    ] {
        let operation = request.operation();
        let mut lake = Lake::of(&[TITLED]);
        lake.add("other", &[TITLED]);
        let (_, skipped) = lake.ask(request).unwrap();
        assert_eq!(skipped, [lines, None], "{operation:?}");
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
