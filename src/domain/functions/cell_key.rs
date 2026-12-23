//! What the cells of a result column are: the kind of the column, and a key
//! per cell that orders it and places it on an axis. A number arrives as
//! text and is compared digit by digit, so two long decimals are never
//! ordered by how they round; floating point only places a mark.

use std::cmp::Ordering;

use crate::domain::types::Timestamp;
use crate::domain::types::database::{DbEncoding, DbResult};

/// What most cells of a column are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Number,
    Time,
    Text,
    /// Base64: the bytes have no order a person reads.
    Binary,
    /// Every cell is NULL, or there is no row.
    Empty,
}

/// One cell. The variants are in sort order: a stray text in a column of
/// numbers comes after them, as SQLite orders it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellKey<'a> {
    /// A date before every other: MySQL's `0000-00-00`, `-infinity`.
    BeforeTime(&'a str),
    Time(Timestamp),
    Number(Number),
    Text(&'a str),
}

/// In the order PostgreSQL gives the special values.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Number {
    NegativeInfinity,
    Finite(Decimal),
    Infinity,
    NaN,
}

/// A decimal number as `0.<digits> * 10^magnitude`, without a zero at either
/// end of the digits, so equal numbers have equal fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decimal {
    /// -1, 0 or 1.
    sign: i8,
    magnitude: i64,
    digits: String,
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        self.sign.cmp(&other.sign).then_with(|| {
            let size = (self.magnitude, &self.digits).cmp(&(other.magnitude, &other.digits));
            if self.sign < 0 { size.reverse() } else { size }
        })
    }
}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The kind of a column and the key of each of its cells, `None` for NULL.
pub fn read_column(result: &DbResult, index: usize) -> (ColumnKind, Vec<Option<CellKey<'_>>>) {
    let column = &result.columns[index];
    let cells: Vec<Option<&str>> = result.rows.iter().map(|row| row[index].as_str()).collect();
    let filled = cells.iter().flatten().count();
    // Most of the cells decide, so one stray text does not hide the numbers
    // of a SQLite column, which holds whatever was put in it.
    let most = |reads: fn(&str) -> bool| {
        cells.iter().flatten().filter(|text| reads(text)).count() * 2 > filled
    };
    let kind = if filled == 0 {
        ColumnKind::Empty
    } else if column.encoding == DbEncoding::Base64 {
        ColumnKind::Binary
    } else if most(|text| read_time(text).is_some()) {
        ColumnKind::Time
    } else if !is_text_type(column.data_type.as_deref()) && most(|text| read_number(text).is_some())
    {
        ColumnKind::Number
    } else {
        ColumnKind::Text
    };
    let key = |text| match kind {
        ColumnKind::Time => match read_time(text) {
            Some(time) => CellKey::Time(time),
            None if text < "0001" => CellKey::BeforeTime(text),
            None => CellKey::Text(text),
        },
        ColumnKind::Number => read_number(text).map_or(CellKey::Text(text), CellKey::Number),
        ColumnKind::Text | ColumnKind::Binary | ColumnKind::Empty => CellKey::Text(text),
    };
    (kind, cells.into_iter().map(|cell| cell.map(key)).collect())
}

/// Where the cell lies on an axis: infinite for an infinite number, `None`
/// for a text and for NaN.
pub fn place_cell(key: &CellKey) -> Option<f64> {
    match key {
        CellKey::Time(time) => Some(time.unix_micros() as f64),
        CellKey::Number(Number::NegativeInfinity) => Some(f64::NEG_INFINITY),
        CellKey::Number(Number::Infinity) => Some(f64::INFINITY),
        CellKey::Number(Number::Finite(decimal)) => {
            let size = format!("0.{}e{}", decimal.digits, decimal.magnitude);
            let size: f64 = size.parse().unwrap_or_default();
            // A number too large for a float still ends on the axis.
            Some(size.min(f64::MAX) * f64::from(decimal.sign))
        }
        CellKey::Number(Number::NaN) | CellKey::BeforeTime(_) | CellKey::Text(_) => None,
    }
}

/// How far `value` is from `low` towards `high`, from 0 to 1; the middle when
/// the two are the same. Halves are subtracted, so no span overflows.
pub fn share_of_span(value: f64, low: f64, high: f64) -> f64 {
    let span = high / 2.0 - low / 2.0;
    if span > 0.0 {
        (value / 2.0 - low / 2.0) / span
    } else {
        0.5
    }
}

/// A column declared as text (`Utf8` in a file) names things even when it
/// holds digits: a zip code, an account number.
fn is_text_type(data_type: Option<&str>) -> bool {
    let declared = data_type.unwrap_or_default().to_lowercase();
    [
        "char", "text", "utf8", "clob", "enum", "uuid", "json", "bool",
    ]
    .iter()
    .any(|name| declared.contains(name))
}

fn read_number(text: &str) -> Option<Number> {
    let float: f64 = text.parse().ok()?;
    if float.is_nan() {
        return Some(Number::NaN);
    }
    let size = text.trim_start_matches(['+', '-']);
    if size.starts_with(['i', 'I']) {
        return Some(if float > 0.0 {
            Number::Infinity
        } else {
            Number::NegativeInfinity
        });
    }
    let (written, exponent) = size.split_once(['e', 'E']).unwrap_or((size, "0"));
    let exponent: i32 = exponent.parse().ok()?;
    let (whole, fraction) = written.split_once('.').unwrap_or((written, ""));
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_start_matches('0');
    let leading_zeros = digits.len() - significant.len();
    let significant = significant.trim_end_matches('0');
    if significant.is_empty() {
        return Some(Number::Finite(Decimal {
            sign: 0,
            magnitude: 0,
            digits: String::new(),
        }));
    }
    Some(Number::Finite(Decimal {
        sign: if text.starts_with('-') { -1 } else { 1 },
        magnitude: whole.len() as i64 - leading_zeros as i64 + i64::from(exponent),
        digits: significant.to_owned(),
    }))
}

/// What the engines leave out of an RFC 3339 time: the zone, the minutes of
/// the zone (PostgreSQL), the seconds, the time of day, the day of the month.
const LEFT_OUT: [&str; 6] = ["", "Z", ":00", ":00Z", "T00:00:00Z", "-01T00:00:00Z"];

fn read_time(text: &str) -> Option<Timestamp> {
    if text.as_bytes().get(4) != Some(&b'-') {
        return None;
    }
    LEFT_OUT
        .iter()
        .find_map(|rest| Timestamp::parse_rfc3339(&format!("{text}{rest}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::DbColumn;
    use serde_json::{Value, json};

    fn column(data_type: Option<&str>, encoding: DbEncoding, cells: &[Option<&str>]) -> DbResult {
        DbResult::new(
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
        )
    }

    fn kind(data_type: Option<&str>, cells: &[&str]) -> ColumnKind {
        let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
        read_column(&column(data_type, DbEncoding::Text, &cells), 0).0
    }

    /// The cells of a column of numbers, smallest first.
    fn sorted(cells: &[&'static str]) -> Vec<String> {
        let mut cells: Vec<(Number, &str)> = cells
            .iter()
            .map(|text| (read_number(text).unwrap(), *text))
            .collect();
        cells.sort_by(|a, b| a.0.cmp(&b.0));
        cells.into_iter().map(|(_, text)| text.to_owned()).collect()
    }

    #[test]
    fn numbers_are_ordered_by_every_digit_and_not_by_their_float() {
        let ordered = [
            "-Infinity",
            "-1e400",
            "-12345678901234567890.1234567891",
            "-12345678901234567890.1234567890",
            "-9",
            "-0.10",
            "0",
            "1.5e-7",
            "0.09",
            "0.1",
            "9",
            "10.0",
            "9223372036854775806",
            "9223372036854775807",
            "12345678901234567890.1234567890",
            "12345678901234567890.1234567891",
            "1e400",
            "inf",
            "NaN",
        ];
        let mut shuffled = ordered;
        shuffled.reverse();
        shuffled.swap(3, 11);
        assert_eq!(sorted(&shuffled), ordered);
        assert_eq!(read_number("1.50"), read_number("+15e-1"));
        assert_eq!(read_number("-0.00"), read_number("0"));
        for text in ["", "-", "1,200", "$3", "12:30", "0x1f", "e5"] {
            assert_eq!(read_number(text), None, "{text}");
        }
    }

    #[test]
    fn place_cell_puts_a_number_and_a_time_on_an_axis() {
        let place = |text| place_cell(&CellKey::Number(read_number(text).unwrap()));
        assert_eq!(place("-12.50"), Some(-12.5));
        assert_eq!(place("0.0000000001"), Some(1e-10));
        assert_eq!(place("0"), Some(0.0));
        assert_eq!(place("1e400"), Some(f64::MAX));
        assert_eq!(place("-inf"), Some(f64::NEG_INFINITY));
        assert_eq!(place("Infinity"), Some(f64::INFINITY));
        assert_eq!(place("NaN"), None);
        assert_eq!(place_cell(&CellKey::Text("12")), None);
        let time = CellKey::Time(read_time("1970-01-02").unwrap());
        assert_eq!(place_cell(&time), Some(86_400_000_000.0));
    }

    #[test]
    fn share_of_span_neither_overflows_nor_divides_by_nothing() {
        assert_eq!(share_of_span(5.0, 0.0, 20.0), 0.25);
        assert_eq!(share_of_span(f64::MAX, f64::MIN, f64::MAX), 1.0);
        assert_eq!(share_of_span(7.0, 7.0, 7.0), 0.5);
    }

    /// Every form an engine prints a date in, and the month SQL groups by.
    #[test]
    fn times_are_read_in_the_form_each_engine_prints() {
        let day = read_time("2024-03-01").unwrap();
        for text in [
            "2024-03-01T00:00:00Z",
            "2024-03-01T00:00:00",
            "2024-03-01 00:00:00",
            "2024-03-01 00:00:00.000",
            "2024-03-01 00:00:00+00",
            "2024-03-01T09:00:00+09:00",
            "2024-03-01 00:00",
            "2024-03",
        ] {
            assert_eq!(read_time(text), Some(day), "{text}");
        }
        for text in ["2024", "2024-13-01", "0000-00-00", "12:30:00", "本番-x"] {
            assert_eq!(read_time(text), None, "{text}");
        }
    }

    #[test]
    fn read_column_tells_the_kind_from_the_cells_and_the_declared_type() {
        assert_eq!(kind(None, &["1", "2.5", "NaN"]), ColumnKind::Number);
        assert_eq!(kind(Some("bigint"), &["1", "2"]), ColumnKind::Number);
        assert_eq!(kind(Some("varchar(12)"), &["0012", "7"]), ColumnKind::Text);
        assert_eq!(kind(Some("Utf8"), &["0012", "7"]), ColumnKind::Text);
        assert_eq!(kind(Some("BOOLEAN"), &["0", "1"]), ColumnKind::Text);
        assert_eq!(
            kind(Some("TEXT"), &["2024-03", "2024-04"]),
            ColumnKind::Time
        );
        assert_eq!(kind(None, &[]), ColumnKind::Empty);
        let nulls = column(None, DbEncoding::Text, &[None, None]);
        assert_eq!(
            read_column(&nulls, 0),
            (ColumnKind::Empty, vec![None, None])
        );
        let binary = column(Some("bytea"), DbEncoding::Base64, &[Some("1"), None]);
        assert_eq!(
            read_column(&binary, 0),
            (ColumnKind::Binary, vec![Some(CellKey::Text("1")), None])
        );
    }

    /// SQLite keeps any value in any column; the numbers stay numbers.
    #[test]
    fn a_stray_text_keeps_its_column_a_number_and_sorts_after_it() {
        let cells = [Some("42"), Some("not a number"), None, Some("1.5")];
        let result = column(None, DbEncoding::Text, &cells);
        let (kind, keys) = read_column(&result, 0);
        assert_eq!(kind, ColumnKind::Number);
        assert_eq!(keys[1], Some(CellKey::Text("not a number")));
        assert!(keys[0] < keys[1] && keys[3] < keys[0], "{keys:?}");
        assert_eq!(keys[2], None);
    }

    #[test]
    fn a_date_that_is_none_sorts_where_the_engine_puts_it() {
        let result = column(
            Some("DATE"),
            DbEncoding::Text,
            &[
                "infinity",
                "2024-03-01",
                "0000-00-00",
                "2023-03-01",
                "2025-01-01",
            ]
            .map(Some),
        );
        let (kind, mut keys) = read_column(&result, 0);
        assert_eq!(kind, ColumnKind::Time);
        keys.sort();
        assert_eq!(keys[0], Some(CellKey::BeforeTime("0000-00-00")));
        assert_eq!(keys[4], Some(CellKey::Text("infinity")));
    }
}
