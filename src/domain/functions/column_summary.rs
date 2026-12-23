//! What each column of a result holds: how many NULLs, how many values that
//! are shown differently, the smallest and the largest exactly as the engine
//! printed them, and how the numbers and dates are spread between the two. A
//! column whose order is not known has neither a smallest nor a largest
//! value. Text is ordered by its characters; the collation of its database
//! does not reach here.

use std::collections::HashSet;

use super::cell_key::{CellKey, place_cell, read_column, read_order, share_of_span};
use crate::domain::types::database::DbResult;

/// Parts the span between the smallest and the largest value is cut into.
pub const SPREAD_PARTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnSummary {
    pub nulls: usize,
    /// Values that are shown differently, NULL not counted. An engine may
    /// take two of them for one: `1.5` and `1.50`, `a` and `A`.
    pub distinct: usize,
    /// `None` when the order of the column is not known.
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    /// How many values lie in each part of the span; `None` unless every
    /// value is a number or every value is a date, in the order of the ends.
    pub spread: Option<[usize; SPREAD_PARTS]>,
}

/// One summary per column of the rows that were fetched.
pub fn summarize_columns(result: &DbResult) -> Vec<ColumnSummary> {
    (0..result.columns.len())
        .map(|index| summarize_column(result, index))
        .collect()
}

fn summarize_column(result: &DbResult, index: usize) -> ColumnSummary {
    let text = |row: usize| result.rows[row][index].as_str();
    let mut rows: Vec<usize> = (0..result.rows.len())
        .filter(|row| text(*row).is_some())
        .collect();
    let nulls = result.rows.len() - rows.len();
    let distinct: HashSet<_> = rows.iter().map(|row| text(*row)).collect();
    match read_order(result, index) {
        Some(keys) => rows.sort_by(|a, b| keys[*a].cmp(&keys[*b])),
        None => rows.clear(),
    }
    let end = |row: Option<&usize>| row.and_then(|row| text(*row)).map(str::to_owned);
    let cells = read_column(result, index);
    let keys: Vec<_> = rows
        .iter()
        .filter_map(|row| cells.keys[*row].as_ref())
        .collect();
    let places: Vec<f64> = keys.iter().copied().filter_map(place_cell).collect();
    // A stray text may be one of the ends, which the spread would not reach.
    let has_spread = !keys.is_empty()
        && !keys.iter().any(|key| matches!(key, CellKey::Text(_)))
        && places.is_sorted();
    ColumnSummary {
        nulls,
        distinct: distinct.len(),
        minimum: end(rows.first()),
        maximum: end(rows.last()),
        spread: has_spread.then(|| count_parts(&places)),
    }
}

/// Infinite values are the smallest or the largest, and on no part.
fn count_parts(places: &[f64]) -> [usize; SPREAD_PARTS] {
    let finite = || places.iter().copied().filter(|place| place.is_finite());
    let low = finite().fold(f64::INFINITY, f64::min);
    let high = finite().fold(f64::NEG_INFINITY, f64::max);
    let mut parts = [0; SPREAD_PARTS];
    for place in finite() {
        let part = (share_of_span(place, low, high) * SPREAD_PARTS as f64) as usize;
        parts[part.min(SPREAD_PARTS - 1)] += 1;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::{DbColumn, DbEncoding, DbStorage};
    use serde_json::{Value, json};

    fn summary(
        data_type: Option<&str>,
        encoding: DbEncoding,
        storage: Option<DbStorage>,
        cells: &[Option<&str>],
    ) -> ColumnSummary {
        let result = DbResult::new(
            vec![DbColumn {
                name: "x".into(),
                data_type: data_type.map(str::to_owned),
                encoding,
                storage,
            }],
            cells
                .iter()
                .map(|cell| vec![cell.map_or(Value::Null, |text| json!(text))])
                .collect(),
            None,
            0,
        );
        summarize_columns(&result).remove(0)
    }

    fn declared(data_type: &str, cells: &[&str]) -> ColumnSummary {
        let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
        summary(Some(data_type), DbEncoding::Text, None, &cells)
    }

    /// A SQLite column.
    fn stored(data_type: Option<&str>, storage: DbStorage, cells: &[&str]) -> ColumnSummary {
        let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
        summary(data_type, DbEncoding::Text, Some(storage), &cells)
    }

    /// Both ends and the spread, or none of the three.
    fn has_order(summary: &ColumnSummary) -> bool {
        assert_eq!(summary.minimum.is_some(), summary.maximum.is_some());
        assert!(summary.minimum.is_some() || summary.spread.is_none());
        summary.minimum.is_some()
    }

    fn ends(summary: &ColumnSummary) -> (Option<&str>, Option<&str>) {
        (summary.minimum.as_deref(), summary.maximum.as_deref())
    }

    /// Two decimals that round to the same float keep their order and every
    /// digit, and the trailing zero the engine printed.
    #[test]
    fn summarize_columns_prints_the_ends_as_the_engine_gave_them() {
        let summary = declared(
            "numeric",
            &[
                "12345678901234567890.1234567891",
                "12345678901234567890.1234567890",
                "9",
            ],
        );
        assert_eq!(
            ends(&summary),
            (Some("9"), Some("12345678901234567890.1234567891"))
        );
        assert_eq!(summary.distinct, 3);
        let summary = declared("numeric", &["-2.50", "-10.00", "3"]);
        assert_eq!(ends(&summary), (Some("-10.00"), Some("3")));
    }

    #[test]
    fn nulls_are_counted_apart_from_the_different_values() {
        let cells = [Some("a"), None, Some(""), Some("a"), None];
        let summary = summary(Some("text"), DbEncoding::Text, None, &cells);
        assert_eq!((summary.nulls, summary.distinct), (2, 2));
        assert_eq!(ends(&summary), (Some(""), Some("a")));
        assert_eq!(summary.spread, None);
    }

    /// What an engine takes for one value depends on its types and its
    /// collations; what is counted here is what can be seen.
    #[test]
    fn different_values_are_counted_as_they_are_shown() {
        for data_type in ["NUMERIC", "TEXT", "DATETIME"] {
            let distinct = |cells: &[&str]| declared(data_type, cells).distinct;
            assert_eq!(distinct(&["0012", "12", "12.0", "12"]), 3);
            assert_eq!(distinct(&["2024-03-01", "2024-03-01 00:00:00"]), 2);
            assert_eq!(distinct(&["a", "A"]), 2);
        }
    }

    /// Their texts are in another order than the values: `10 days` is
    /// before `9 days`, `{10}` before `{9}`, and an enum has its own.
    #[test]
    fn a_type_whose_order_is_not_known_has_no_ends() {
        for (data_type, cells) in [
            ("Interval(MonthDayNano)", ["10 days", "9 days", "2 hours"]),
            ("TIME", ["100:00:00", "-05:00:00", "20:00:00"]),
            ("Time64(µs)", ["10:00:00", "09:00:00", "08:00:00"]),
            ("INT4[]", ["{10}", "{9}", "{1,2}"]),
            ("List(Int64, field: 'l')", ["[10]", "[9]", "[]"]),
            ("Dictionary(UInt8, Utf8)", ["low", "high", "middle"]),
            ("ENUM", ["low", "high", "middle"]),
            ("json", ["{}", "[]", "1"]),
            ("money", ["$9.00", "$10.00", "$1.00"]),
            ("BIT", ["10", "9", "1"]),
        ] {
            let summary = declared(data_type, &cells);
            assert!(!has_order(&summary), "{data_type}: {summary:?}");
            assert_eq!(summary.distinct, 3, "{data_type}");
        }
    }

    /// The engine compares the texts, whatever they look like.
    #[test]
    fn a_text_column_is_ordered_as_text() {
        let ends_of = |cells: &[&str]| {
            let summary = declared("TEXT", cells);
            (summary.minimum.unwrap(), summary.maximum.unwrap())
        };
        let pair = |low: &str, high: &str| (low.to_owned(), high.to_owned());
        assert_eq!(
            ends_of(&[
                "2024-03-01",
                "1999/12/31",
                "2023-01-01",
                "2001-1-5",
                "2022-01-01"
            ]),
            pair("1999/12/31", "2024-03-01")
        );
        assert_eq!(ends_of(&["9", "10", "0012"]), pair("0012", "9"));
        // One form: the order of the texts is the order of the dates.
        let dates = declared("TEXT", &["2024-03-02", "2024-03-01", "2024-03-09"]);
        assert_eq!(ends(&dates), (Some("2024-03-01"), Some("2024-03-09")));
        assert!(dates.spread.is_some());
    }

    /// SQLite orders a value by what it is stored as, whatever the column was
    /// declared as, if at all.
    #[test]
    fn sqlite_orders_a_column_by_what_it_stored() {
        use DbStorage::{Mixed, Numbers, Texts};
        for data_type in [None, Some("STRING"), Some("TEXT"), Some("INTEGER")] {
            let ends_of = |storage, cells: &[&str]| {
                let summary = stored(data_type, storage, cells);
                summary.minimum.zip(summary.maximum)
            };
            let pair = |low: &str, high: &str| Some((low.to_owned(), high.to_owned()));
            assert_eq!(ends_of(Numbers, &["10", "9", "100"]), pair("9", "100"));
            assert_eq!(ends_of(Numbers, &["-1.5", "inf"]), pair("-1.5", "inf"));
            assert_eq!(ends_of(Texts, &["10", "9", "100"]), pair("10", "9"));
            // Numbers come before texts, and which is which is not known.
            assert_eq!(ends_of(Mixed, &["10", "9", "x"]), None);
        }
        // Without a type and without a storage class nothing is known.
        let cells = ["10", "9"].map(Some);
        assert!(!has_order(&summary(None, DbEncoding::Text, None, &cells)));
    }

    /// SQLite keeps a date as a text, so that is how the ends are found. The
    /// spread is over time: it is left out when the two orders differ.
    #[test]
    fn sqlite_orders_its_dates_as_texts() {
        let dates = |cells: &[&str]| stored(Some("DATETIME"), DbStorage::Texts, cells);
        let summary = dates(&["2024-03-01T09:00:00Z", "2024-03-01 10:00:00"]);
        assert_eq!(
            ends(&summary),
            (Some("2024-03-01 10:00:00"), Some("2024-03-01T09:00:00Z"))
        );
        assert_eq!(summary.spread, None);
        let summary = dates(&["2024-03-01T10:00:00+09:00", "2024-03-01T09:00:00+00:00"]);
        assert_eq!(ends(&summary).1, Some("2024-03-01T10:00:00+09:00"));
        assert_eq!(summary.spread, None);
        let summary = dates(&["2024-03-01", "2024-03-09", "03/15/2020"]);
        assert_eq!(ends(&summary).0, Some("03/15/2020"));
        assert_eq!(summary.spread, None);
        let summary = dates(&["2024-03-02", "2024-03-01", "2024-03-01"]);
        assert_eq!(ends(&summary), (Some("2024-03-01"), Some("2024-03-02")));
        assert_eq!(summary.spread, Some([2, 0, 0, 0, 0, 0, 0, 1]));
    }

    /// The ends of a declared date are printed when every cell is one, or
    /// has a place every engine agrees on.
    #[test]
    fn a_date_no_reader_knows_leaves_the_ends_out() {
        let dates = |odd| declared("DATE", &["2024-03-01", odd, "2023-03-01"]);
        assert_eq!(ends(&dates("infinity")).1, Some("infinity"));
        assert_eq!(ends(&dates("-infinity")).0, Some("-infinity"));
        assert_eq!(ends(&dates("0000-00-00")).0, Some("0000-00-00"));
        for odd in [
            "10000-01-01",
            "+10000-01-01",
            "2024-00-00",
            "-0043-03-15",
            "soon",
        ] {
            assert!(!has_order(&dates(odd)), "{odd}");
        }
    }

    #[test]
    fn booleans_are_ordered_in_the_two_ways_an_engine_prints_them() {
        let summary = declared("BOOL", &["true", "false"]);
        assert_eq!(ends(&summary), (Some("false"), Some("true")));
        assert_eq!(
            ends(&declared("BOOLEAN", &["1", "0"])),
            (Some("0"), Some("1"))
        );
        assert!(!has_order(&declared("BOOLEAN", &["10", "2"])));
    }

    #[test]
    fn a_column_without_values_has_no_ends() {
        let summary = summary(Some("int"), DbEncoding::Text, None, &[None, None]);
        assert_eq!((summary.nulls, summary.distinct), (2, 0));
        assert_eq!(ends(&summary), (None, None));
        assert_eq!(summary.spread, None);
    }

    #[test]
    fn binary_cells_are_counted_and_not_ordered() {
        let cells = [Some("AAEC"), Some("AAEC"), None];
        let summary = summary(Some("bytea"), DbEncoding::Base64, None, &cells);
        assert_eq!((summary.nulls, summary.distinct), (1, 1));
        assert_eq!(ends(&summary), (None, None));
    }

    /// One far value leaves the others in the first part, and it is there.
    #[test]
    fn the_spread_shows_an_outlier_and_skips_what_has_no_place() {
        let numbers = ["0", "1", "1", "2", "800", "Infinity", "NaN"];
        let summary = declared("numeric", &numbers);
        assert_eq!(summary.spread, Some([4, 0, 0, 0, 0, 0, 0, 1]));
        assert_eq!(ends(&summary), (Some("0"), Some("NaN")));
        assert_eq!(
            declared("int", &["7", "7"])
                .spread
                .unwrap()
                .iter()
                .sum::<usize>(),
            2
        );
        let dates = declared("date", &["2024-01-01", "2024-01-08", "2024-01-09"]);
        assert_eq!(dates.spread, Some([1, 0, 0, 0, 0, 0, 0, 2]));
    }
}
