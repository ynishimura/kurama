//! What the pinned engine leaves out of a CSV file, and what kurama says
//! about it.
use super::super::{Analysis, ScannedColumns, execute};
use super::*;
use crate::domain::types::dataset::{DataArgs, DataRequest, DataResult};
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
        self.ask(query(sql))
    }
}

fn query(sql: &str) -> DataRequest {
    DataRequest::Query(DataArgs {
        sql: Some(sql.into()),
        ..DataArgs::default()
    })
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

/// The rows of `result`, a line of text each, without the columns that only
/// another file has.
fn read_lines(result: &DataResult) -> Vec<String> {
    let line = |row: &Vec<CellValue>| {
        let cells = row.iter().filter_map(CellValue::as_str);
        cells.collect::<Vec<_>>().join(",")
    };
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

/// In a glob the count is of the first file, whatever the engine does with the
/// others: the rows of that file are read below as many lines.
#[test]
fn data_leading_lines_of_a_glob_are_those_of_its_first_file() {
    for (name, text, leading, rows) in FILES {
        for other in [text, WHOLE, TITLED, TITLED_TWICE, ""] {
            for union_by_name in [false, true] {
                let run = format!("{name} {other:?} {union_by_name}");
                let mut lake = Lake::of(&[text, other]);
                lake.analysis.sources[0].union_by_name = union_by_name;
                let Ok((result, skipped)) = lake.query("SELECT * FROM data") else {
                    assert_ne!(other, text, "{run}");
                    continue;
                };
                assert_eq!(skipped, [(leading > 0).then_some(leading)], "{run}");
                let read = &read_lines(&result)[..rows];
                assert_eq!(read, last_lines(text, rows), "{run}");
            }
        }
    }
}

/// Where the engine takes `#` for the start of a comment it loses whole rows and
/// the ends of values. It says so unless the source names the character, and with
/// an empty one everything is a row or an error.
#[test]
fn data_a_guessed_comment_is_named_and_an_empty_one_reads_everything() {
    let rows = |lines: &[&str]| -> Option<Vec<String>> {
        Some(lines.iter().map(|line| line.to_string()).collect())
    };
    for (text, guessed, commented, whole) in [
        (
            WHOLE,
            false,
            rows(&["1,10", "2,20"]),
            rows(&["1,10", "2,20"]),
        ),
        (
            "id,amount\n1,10\n#2,20\n3,30\n",
            true,
            rows(&["1,10", "3,30"]),
            rows(&["1,10", "#2,20", "3,30"]),
        ),
        (
            "id,color\n1,red\n#2,blue\n3,c#d\n4, #e\n",
            true,
            rows(&["1,red", "3,c"]),
            rows(&["1,red", "#2,blue", "3,c#d", "4, #e"]),
        ),
        ("id,tag\n1,#a\n2,b\n", false, None, rows(&["1,#a", "2,b"])),
        ("id,n\n#1,3\n#2,4\n", false, None, rows(&["#1,3", "#2,4"])),
    ] {
        for (comment, expected) in [
            (None, if guessed { &commented } else { &whole }),
            (Some("#"), &commented),
            (Some(""), &whole),
        ] {
            let Some(expected) = expected else { continue };
            let mut lake = Lake::of(&[text]);
            lake.analysis.sources[0].comment = comment.map(Into::into);
            lake.analysis.request = query("SELECT * FROM data");
            let done = execute(lake.analysis, Arc::default(), &ScannedColumns::default()).unwrap();
            let named = done.sources[0].guessed_comment.as_deref();
            assert_eq!(
                named,
                (guessed && comment.is_none()).then_some("#"),
                "{text}"
            );
            let read = read_lines(done.result.result.as_ref().unwrap());
            assert_eq!(&read, expected, "{comment:?} {text}");
        }
    }
}

/// Dates that are dates in both orders are read in one of them, and the source
/// says in which. One day after the 12th settles it, in any column.
#[test]
fn data_a_guessed_order_of_day_and_month_is_named() {
    let day_first = Some("%d/%m/%Y");
    for (dates, date, timestamp) in [
        (["01/02/2024", "03/04/2024"], day_first, None),
        (["1/2/24", "3/4/24"], Some("%d/%m/%y"), None),
        (["05/12/24", "31/12/24"], Some("%y/%m/%d"), None),
        (["05/12/24", "45/12/24"], None, None),
        (["01-02-2024", "03-04-2024"], Some("%d-%m-%Y"), None),
        (["01/02/2024", "13/04/2024"], None, None),
        (["01/02/2024", "03/14/2024"], None, None),
        (["2024-01-02", "2024-03-04"], None, None),
        (["2024/01/02", "2024/03/04"], None, None),
        (["one", "two"], None, None),
        (
            ["01/02/2024 10:00:00", "03/04/2024 11:00:00"],
            None,
            Some("%d/%m/%Y %H:%M:%S"),
        ),
        (["01/02/2024 10:00:00", "13/04/2024 11:00:00"], None, None),
        (["01/02/2024 10:00:00", "03/14/2024 11:00:00"], None, None),
        (
            ["01/02/2024 10:00:00 PM", "03/04/2024 11:00:00 AM"],
            None,
            Some("%m/%d/%Y %I:%M:%S %p"),
        ),
    ] {
        let text = format!("day,n\n{},1\n{},2\n", dates[0], dates[1]);
        let asked = |change: &dyn Fn(&mut DataSource)| {
            let mut lake = Lake::of(&[&text]);
            change(&mut lake.analysis.sources[0]);
            lake.analysis.request = query("SELECT * FROM data");
            let done = execute(lake.analysis, Arc::default(), &ScannedColumns::default()).unwrap();
            let source = &done.sources[0];
            let guesses = [
                &source.guessed_date_format,
                &source.guessed_timestamp_format,
            ];
            guesses.map(|guess| guess.as_deref().map(str::to_owned))
        };
        let guessed = [date, timestamp].map(|guess| guess.map(str::to_owned));
        assert_eq!(asked(&|_| ()), guessed, "{dates:?}");
        let typed = |name: &str| {
            let types = [("DAY".to_owned(), name.to_owned())];
            asked(&|source: &mut DataSource| source.types = types.clone().into())
        };
        assert_eq!(typed("VARCHAR"), [None, None], "{dates:?}");
        if date.is_some() {
            assert_eq!(typed("date"), guessed, "{dates:?}");
        }
        if timestamp.is_some() {
            assert_eq!(typed("datetime"), guessed, "{dates:?}");
        }
        let given = |source: &mut DataSource| {
            source.date_format = date.map(Into::into);
            source.timestamp_format = timestamp.map(Into::into);
        };
        assert_eq!(asked(&given), [None, None], "{dates:?}");
    }
    // One column says how the other is written, and each says it of itself.
    for text in [
        "a,b\n01/02/2024,13/01/2024\n03/04/2024,14/01/2024\n",
        "a,b\n13/01/2024,01/13/2024\n14/01/2024,01/14/2024\n",
    ] {
        let lake = Lake::of(&[text]);
        let mut analysis = lake.analysis;
        analysis.request = query("SELECT * FROM data");
        let done = execute(analysis, Arc::default(), &ScannedColumns::default()).unwrap();
        assert_eq!(done.sources[0].guessed_date_format, None, "{text}");
        drop(lake.directory);
    }
}

/// The engine guesses no delimiter but the usual ones, so a file with another
/// one keeps its comments where only the delimiter is given.
#[test]
fn data_a_delimiter_changes_nothing_about_comments() {
    let lake = Lake::of(&["id~amount\n1~10\n# note\n3~30\n"]).format(None, Some("~"));
    let (result, _) = lake.query("SELECT * FROM data").unwrap();
    assert_eq!(read_lines(&result), ["1,10", "3,30"]);
}

/// The first file need not have a column that the source gives a type.
#[test]
fn data_leading_lines_are_counted_where_another_file_has_the_typed_column() {
    let mut lake = Lake::of(&[TITLED, "id,amount,note\n5,50,late\n"]);
    lake.analysis.sources[0].union_by_name = true;
    lake.analysis.sources[0].types = [("note".into(), "VARCHAR".into())].into();
    let (result, skipped) = lake.query("SELECT * FROM data").unwrap();
    assert_eq!((result.row_count, skipped), (3, vec![Some(1)]));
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
        (None, vec![TITLED, "", WHOLE], 3, Some(1)),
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
        ("SELECT 1 FROM Orders", [Some(1), None]),
        ("SELECT 'data' AS other", [None, None]),
    ] {
        let mut lake = Lake::of(&[TITLED]);
        lake.analysis.sources[0].alias = Some("orders".into());
        lake.add("other", &[TITLED]);
        assert_eq!(lake.query(sql).unwrap().1, skipped, "{sql}");
    }
}
