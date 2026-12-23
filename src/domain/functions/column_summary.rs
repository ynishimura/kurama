//! What each column of a result holds: how many NULLs and different values,
//! the smallest and the largest exactly as the engine printed them, and how
//! the numbers and dates are spread between the two.

use super::cell_key::{ColumnKind, place_cell, read_column, share_of_span};
use crate::domain::types::database::DbResult;

/// Parts the span between the smallest and the largest value is cut into.
pub const SPREAD_PARTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnSummary {
    pub nulls: usize,
    /// Different values, NULL not counted.
    pub distinct: usize,
    /// `None` when nothing in the column has an order.
    pub minimum: Option<String>,
    pub maximum: Option<String>,
    /// How many values lie in each part of the span; `None` for a column
    /// that is neither numbers nor dates.
    pub spread: Option<[usize; SPREAD_PARTS]>,
}

/// One summary per column of the rows that were fetched.
pub fn summarize_columns(result: &DbResult) -> Vec<ColumnSummary> {
    (0..result.columns.len())
        .map(|index| summarize_column(result, index))
        .collect()
}

fn summarize_column(result: &DbResult, index: usize) -> ColumnSummary {
    let (kind, keys) = read_column(result, index);
    let places: Vec<f64> = keys.iter().flatten().filter_map(place_cell).collect();
    let mut rows: Vec<usize> = (0..keys.len()).filter(|row| keys[*row].is_some()).collect();
    rows.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
    let nulls = keys.len() - rows.len();
    let text = |row: Option<&usize>| {
        row.filter(|_| kind != ColumnKind::Binary)
            .and_then(|row| result.rows[*row][index].as_str())
            .map(str::to_owned)
    };
    let (minimum, maximum) = (text(rows.first()), text(rows.last()));
    rows.dedup_by(|a, b| keys[*a] == keys[*b]);
    ColumnSummary {
        nulls,
        distinct: rows.len(),
        minimum,
        maximum,
        spread: matches!(kind, ColumnKind::Number | ColumnKind::Time).then(|| count_parts(&places)),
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

    fn summary(encoding: DbEncoding, cells: &[Option<&str>]) -> ColumnSummary {
        let result = DbResult::new(
            vec![DbColumn {
                name: "x".into(),
                data_type: None,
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

    fn of(cells: &[&str]) -> ColumnSummary {
        summary(
            DbEncoding::Text,
            &cells.iter().map(|cell| Some(*cell)).collect::<Vec<_>>(),
        )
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
        let summary = summary(DbEncoding::Text, &cells);
        assert_eq!((summary.nulls, summary.distinct), (2, 2));
        assert_eq!(ends(&summary), (Some(""), Some("a")));
        assert_eq!(summary.spread, None);
        // 1.5 and 1.50 are one number.
        assert_eq!(of(&["1.5", "1.50", "2"]).distinct, 2);
    }

    #[test]
    fn a_column_without_values_has_no_ends() {
        let summary = summary(DbEncoding::Text, &[None, None]);
        assert_eq!((summary.nulls, summary.distinct), (2, 0));
        assert_eq!(ends(&summary), (None, None));
        assert_eq!(summary.spread, None);
    }

    #[test]
    fn binary_cells_are_counted_and_not_ordered() {
        let summary = summary(DbEncoding::Base64, &[Some("AAEC"), Some("AAEC"), None]);
        assert_eq!((summary.nulls, summary.distinct), (1, 1));
        assert_eq!(ends(&summary), (None, None));
    }

    /// One far value leaves the others in the first part, and it is there.
    #[test]
    fn the_spread_shows_an_outlier_and_skips_what_has_no_place() {
        let summary = of(&["0", "1", "1", "2", "800", "Infinity", "NaN"]);
        assert_eq!(summary.spread, Some([4, 0, 0, 0, 0, 0, 0, 1]));
        assert_eq!(ends(&summary), (Some("0"), Some("NaN")));
        assert_eq!(of(&["7", "7"]).spread.unwrap().iter().sum::<usize>(), 2);
        let dates = of(&["2024-01-01", "2024-01-08", "2024-01-09"]);
        assert_eq!(dates.spread, Some([1, 0, 0, 0, 0, 0, 0, 2]));
    }
}
