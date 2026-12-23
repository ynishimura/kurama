//! What each column of a result holds: how many NULLs and different values,
//! the smallest and the largest exactly as the engine printed them, and how
//! the numbers and dates are spread between the two. A column whose order is
//! not known has neither a smallest nor a largest value. Text is ordered by
//! its characters; the collation of its database does not reach here.

use std::collections::HashSet;

use super::cell_key::{CellOrder, ColumnKind, place_cell, read_column, share_of_span};
use super::declared_type::DeclaredType;
use crate::domain::types::database::DbResult;

/// Parts the span between the smallest and the largest value is cut into.
pub const SPREAD_PARTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnSummary {
    pub nulls: usize,
    /// Different values, NULL not counted.
    pub distinct: usize,
    /// `None` when the order of the column is not known.
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    /// How many values lie in each part of the span; `None` for a column
    /// without ends or of neither numbers nor dates.
    pub spread: Option<[usize; SPREAD_PARTS]>,
}

/// One summary per column of the rows that were fetched.
pub fn summarize_columns(result: &DbResult) -> Vec<ColumnSummary> {
    (0..result.columns.len())
        .map(|index| summarize_column(result, index))
        .collect()
}

fn summarize_column(result: &DbResult, index: usize) -> ColumnSummary {
    let cells = read_column(result, index);
    let keys = &cells.keys;
    let text = |row: usize| result.rows[row][index].as_str();
    let mut rows: Vec<usize> = (0..keys.len()).filter(|row| keys[*row].is_some()).collect();
    // Equal numbers are one value; of every other type equal texts are.
    let distinct = if cells.declared == DeclaredType::Number {
        let mut keys: Vec<_> = keys.iter().flatten().collect();
        keys.sort();
        keys.dedup();
        keys.len()
    } else {
        rows.iter()
            .map(|row| text(*row))
            .collect::<HashSet<_>>()
            .len()
    };
    let nulls = keys.len() - rows.len();
    match cells.order {
        CellOrder::Text => rows.sort_by_key(|row| text(*row)),
        CellOrder::Key => rows.sort_by_key(|row| &keys[*row]),
        CellOrder::Unknown => rows.clear(),
    }
    let end = |row: Option<&usize>| row.and_then(|row| text(*row)).map(str::to_owned);
    let has_spread =
        !rows.is_empty() && matches!(cells.kind, ColumnKind::Number | ColumnKind::Time);
    let places: Vec<f64> = keys.iter().flatten().filter_map(place_cell).collect();
    ColumnSummary {
        nulls,
        distinct,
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
    use crate::domain::types::database::{DbColumn, DbEncoding};
    use serde_json::{Value, json};

    fn summary(
        data_type: Option<&str>,
        encoding: DbEncoding,
        cells: &[Option<&str>],
    ) -> ColumnSummary {
        let result = DbResult::new(
            vec![DbColumn {
                name: "x".into(),
                data_type: data_type.map(str::to_owned),
                encoding,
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

    fn declared(data_type: Option<&str>, cells: &[&str]) -> ColumnSummary {
        let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
        summary(data_type, DbEncoding::Text, &cells)
    }

    fn of(cells: &[&str]) -> ColumnSummary {
        declared(None, cells)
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
        let summary = of(&[
            "12345678901234567890.1234567891",
            "12345678901234567890.1234567890",
            "9",
        ]);
        assert_eq!(
            ends(&summary),
            (Some("9"), Some("12345678901234567890.1234567891"))
        );
        assert_eq!(summary.distinct, 3);
        let summary = of(&["-2.50", "-10.00", "3"]);
        assert_eq!(ends(&summary), (Some("-10.00"), Some("3")));
    }

    #[test]
    fn nulls_are_counted_apart_from_the_different_values() {
        let cells = [Some("a"), None, Some(""), Some("a"), None];
        let summary = summary(Some("text"), DbEncoding::Text, &cells);
        assert_eq!((summary.nulls, summary.distinct), (2, 2));
        assert_eq!(ends(&summary), (Some(""), Some("a")));
        assert_eq!(summary.spread, None);
    }

    /// `1.5` and `1.50` are one number to a numeric column; anywhere else
    /// two texts are two values.
    #[test]
    fn different_values_are_counted_as_the_type_compares_them() {
        let distinct = |data_type, cells: &[&str]| declared(data_type, cells).distinct;
        assert_eq!(distinct(Some("NUMERIC"), &["1.5", "1.50", "2"]), 2);
        assert_eq!(distinct(Some("FLOAT8"), &["-0.0", "0.0", "NaN", "NaN"]), 2);
        assert_eq!(distinct(None, &["0012", "12", "12.0"]), 3);
        assert_eq!(distinct(Some("VARCHAR"), &["0012", "12", "12"]), 2);
        let dates = ["2024-03-01", "2024-03-01 00:00:00", "2024-03"];
        assert_eq!(distinct(Some("TEXT"), &dates), 3);
        assert_eq!(distinct(Some("DATETIME"), &dates), 3);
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
            let summary = declared(Some(data_type), &cells);
            assert!(!has_order(&summary), "{data_type}: {summary:?}");
            assert_eq!(summary.distinct, 3, "{data_type}");
        }
    }

    /// The engine compares the texts, whatever they look like.
    #[test]
    fn a_text_column_is_ordered_as_text() {
        let ends_of = |cells: &[&str]| {
            let summary = declared(Some("TEXT"), cells);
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
        let dates = declared(Some("TEXT"), &["2024-03-02", "2024-03-01", "2024-03-09"]);
        assert_eq!(ends(&dates), (Some("2024-03-01"), Some("2024-03-09")));
        assert!(dates.spread.is_some());
    }

    /// SQLite declares no type for an expression. Numbers are ordered as
    /// numbers and texts as texts; which of the two a mix is, is not known.
    #[test]
    fn a_column_without_a_type_has_ends_when_its_cells_are_of_one_kind() {
        assert_eq!(ends(&of(&["10", "9.5", "-3"])), (Some("-3"), Some("10")));
        assert_eq!(ends(&of(&["b", "a", "c"])), (Some("a"), Some("c")));
        assert!(!has_order(&of(&["10", "9", "many"])));
        // No engine prints a number with a zero before it: this is a text.
        assert!(!has_order(&of(&["10", "9", "0012"])));
    }

    /// The ends of a declared date are printed when every cell is one, or
    /// has a place every engine agrees on.
    #[test]
    fn a_date_no_reader_knows_leaves_the_ends_out() {
        let dates = |odd| declared(Some("DATE"), &["2024-03-01", odd, "2023-03-01"]);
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
        let summary = declared(Some("BOOL"), &["true", "false"]);
        assert_eq!(ends(&summary), (Some("false"), Some("true")));
        assert_eq!(
            ends(&declared(Some("BOOLEAN"), &["1", "0"])),
            (Some("0"), Some("1"))
        );
        assert!(!has_order(&declared(Some("BOOLEAN"), &["10", "2"])));
    }

    #[test]
    fn a_column_without_values_has_no_ends() {
        let summary = summary(Some("int"), DbEncoding::Text, &[None, None]);
        assert_eq!((summary.nulls, summary.distinct), (2, 0));
        assert_eq!(ends(&summary), (None, None));
        assert_eq!(summary.spread, None);
    }

    #[test]
    fn binary_cells_are_counted_and_not_ordered() {
        let cells = [Some("AAEC"), Some("AAEC"), None];
        let summary = summary(Some("bytea"), DbEncoding::Base64, &cells);
        assert_eq!((summary.nulls, summary.distinct), (1, 1));
        assert_eq!(ends(&summary), (None, None));
    }

    /// One far value leaves the others in the first part, and it is there.
    #[test]
    fn the_spread_shows_an_outlier_and_skips_what_has_no_place() {
        let numbers = ["0", "1", "1", "2", "800", "Infinity", "NaN"];
        let summary = declared(Some("numeric"), &numbers);
        assert_eq!(summary.spread, Some([4, 0, 0, 0, 0, 0, 0, 1]));
        assert_eq!(ends(&summary), (Some("0"), Some("NaN")));
        assert_eq!(of(&["7", "7"]).spread.unwrap().iter().sum::<usize>(), 2);
        let dates = of(&["2024-01-01", "2024-01-08", "2024-01-09"]);
        assert_eq!(dates.spread, Some([1, 0, 0, 0, 0, 0, 0, 2]));
    }
}
