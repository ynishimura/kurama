//! What the cells of a result column are: what a chart takes the column for,
//! a key per cell that places it on an axis, and the order of the engine when
//! it is known. A number arrives as text and is compared digit by digit, so
//! two long decimals are never ordered by how they round; floating point only
//! places a mark.

use std::cmp::Ordering;

use super::declared_type::{DeclaredType, read_declared_type};
use crate::domain::types::Timestamp;
use crate::domain::types::database::{DbEncoding, DbResult, DbStorage};

/// What a chart takes the cells of a column for.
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

#[derive(Debug, PartialEq)]
pub struct ColumnCells<'a> {
    pub kind: ColumnKind,
    /// One per row; `None` for NULL.
    pub keys: Vec<Option<CellKey<'a>>>,
}

/// One cell. The variants are in sort order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CellKey<'a> {
    /// `-infinity`, and MySQL's `0000-00-00`.
    BeforeTime,
    Time(Timestamp),
    AfterTime,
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

/// What a chart draws the cells of a column as.
pub fn read_column(result: &DbResult, index: usize) -> ColumnCells<'_> {
    let column = &result.columns[index];
    let declared = read_declared_type(column.data_type.as_deref());
    let cells: Vec<Option<&str>> = result.rows.iter().map(|row| row[index].as_str()).collect();
    let texts: Vec<&str> = cells.iter().copied().flatten().collect();
    // Most of the cells decide, so one stray text does not hide the numbers
    // of a SQLite column, which holds whatever was put in it.
    let most =
        |reads: fn(&str) -> bool| texts.iter().filter(|text| reads(text)).count() * 2 > texts.len();
    let holds_numbers = || match column.storage {
        Some(DbStorage::Numbers) => declared != DeclaredType::Boolean,
        Some(DbStorage::Texts) => false,
        Some(DbStorage::Mixed) | None => {
            matches!(declared, DeclaredType::Number | DeclaredType::Nothing)
                && most(|text| read_number(text).is_some())
        }
    };
    let kind = if texts.is_empty() {
        ColumnKind::Empty
    } else if column.encoding == Some(DbEncoding::Base64) {
        ColumnKind::Binary
    } else if are_dates_of_one_form(&texts)
        || declared == DeclaredType::Time && most(|text| read_time_key(text).is_some())
    {
        ColumnKind::Time
    } else if holds_numbers() {
        ColumnKind::Number
    } else {
        ColumnKind::Text
    };
    let read_key = |text| {
        let key = match kind {
            ColumnKind::Time => read_time_key(text),
            ColumnKind::Number => read_number(text).map(CellKey::Number),
            ColumnKind::Text | ColumnKind::Binary | ColumnKind::Empty => None,
        };
        key.unwrap_or(CellKey::Text(text))
    };
    ColumnCells {
        kind,
        keys: cells.iter().map(|cell| cell.map(read_key)).collect(),
    }
}

/// What the engine of the result orders a column by, one key per row with
/// `None` for NULL. `None` when the order is not known: SQLite orders a value
/// by what it is stored as, every other engine by the type of the column.
pub fn read_order(result: &DbResult, index: usize) -> Option<Vec<Option<CellKey<'_>>>> {
    let column = &result.columns[index];
    if column.encoding == Some(DbEncoding::Base64) {
        return None;
    }
    let declared = read_declared_type(column.data_type.as_deref());
    let read_key = |text| match (column.storage, declared) {
        (Some(DbStorage::Numbers), _) | (None, DeclaredType::Number) => {
            read_number(text).map(CellKey::Number)
        }
        (Some(DbStorage::Texts), _) | (None, DeclaredType::Text) => Some(CellKey::Text(text)),
        (None, DeclaredType::Time) => read_time_key(text),
        // The two ways a boolean is printed have the order of their texts.
        (None, DeclaredType::Boolean) => ["0", "1", "false", "true"]
            .contains(&text)
            .then_some(CellKey::Text(text)),
        // Numbers come before texts, and which cell is which is not told.
        (Some(DbStorage::Mixed), _) | (None, DeclaredType::Other | DeclaredType::Nothing) => None,
    };
    let cells = result.rows.iter().map(|row| match row[index].as_str() {
        Some(text) => read_key(text).map(Some),
        None => Some(None),
    });
    cells.collect()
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
        CellKey::Number(Number::NaN)
        | CellKey::BeforeTime
        | CellKey::AfterTime
        | CellKey::Text(_) => None,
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
/// the zone (PostgreSQL), the seconds, the time of day.
const LEFT_OUT: [&str; 5] = ["", "Z", ":00", ":00Z", "T00:00:00Z"];

fn read_time(text: &str) -> Option<Timestamp> {
    if text.as_bytes().get(4) != Some(&b'-') {
        return None;
    }
    LEFT_OUT
        .iter()
        .find_map(|rest| Timestamp::parse_rfc3339(&format!("{text}{rest}")))
}

/// A cell of a date column that is no date of the calendar has a place only
/// when every engine that prints it puts it there.
fn read_time_key(text: &str) -> Option<CellKey<'_>> {
    match text {
        "-infinity" => Some(CellKey::BeforeTime),
        "infinity" => Some(CellKey::AfterTime),
        _ if text.starts_with("0000-00-00") => Some(CellKey::BeforeTime),
        _ => read_time(text).map(CellKey::Time),
    }
}

/// Texts that are all dates and all written alike are dates, whatever their
/// column was declared as.
fn are_dates_of_one_form(texts: &[&str]) -> bool {
    let form = |text: &str| text.replace(|c: char| c.is_ascii_digit(), "0");
    let Some(first) = texts.first() else {
        return false;
    };
    let first = form(first);
    texts
        .iter()
        .all(|text| read_time(text).is_some() && form(text) == first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::DbColumn;

    fn column(
        data_type: Option<&str>,
        encoding: Option<DbEncoding>,
        cells: &[Option<&str>],
    ) -> DbResult {
        DbResult::new(
            vec![DbColumn {
                name: "x".into(),
                data_type: data_type.map(str::to_owned),
                encoding,
                storage: None,
            }],
            cells
                .iter()
                .map(|cell| vec![cell.map(str::to_owned).into()])
                .collect(),
            None,
            0,
        )
    }

    fn kind(data_type: Option<&str>, cells: &[&str]) -> ColumnKind {
        let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
        read_column(&column(data_type, None, &cells), 0).kind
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

    /// Every form an engine prints a date in. A month is none: a code such
    /// as `1203-11` looks the same.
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
        ] {
            assert_eq!(read_time(text), Some(day), "{text}");
        }
        for text in [
            "2024",
            "2024-13-01",
            "0000-00-00",
            "2024-03",
            "12:30:00",
            "本番-x",
        ] {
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
        assert_eq!(kind(Some("BIT"), &["0", "1"]), ColumnKind::Text);
        assert_eq!(kind(None, &[]), ColumnKind::Empty);
        let nulls = column(None, None, &[None, None]);
        assert_eq!(read_column(&nulls, 0).keys, [None, None]);
        let binary = column(Some("bytea"), Some(DbEncoding::Base64), &[Some("1"), None]);
        let cells = read_column(&binary, 0);
        assert_eq!(cells.kind, ColumnKind::Binary);
        assert_eq!(cells.keys, [Some(CellKey::Text("1")), None]);
        // A SQLite column of texts with bytes among them.
        let mut mixed = column(
            Some("TEXT"),
            Some(DbEncoding::Base64),
            &[Some("AAEC"), Some("b")],
        );
        mixed.columns[0].storage = Some(DbStorage::Texts);
        assert_eq!(read_order(&mixed, 0), None);
    }

    /// Only a declared date holds dates of any form; a text is one when all
    /// of its column are, written alike.
    #[test]
    fn texts_are_dates_only_when_all_are_of_one_form() {
        assert_eq!(
            kind(Some("TEXT"), &["2024-03-01", "2024-04-01"]),
            ColumnKind::Time
        );
        assert_eq!(kind(None, &["2024-03-01", "2024-04-01"]), ColumnKind::Time);
        for other in ["1999/12/31", "2024-04-01 10:00:00", "2024-04", "n/a"] {
            let cells = ["2024-03-01", "2024-03-02", other];
            assert_eq!(kind(Some("TEXT"), &cells), ColumnKind::Text, "{other}");
            assert_eq!(kind(Some("DATE"), &cells), ColumnKind::Time, "{other}");
        }
        for data_type in [Some("TEXT"), None] {
            assert_eq!(kind(data_type, &["1001-01", "1203-11"]), ColumnKind::Text);
        }
    }

    /// SQLite keeps any value in any column: what is stored decides, and of
    /// a mix the declared type and most of the cells.
    #[test]
    fn a_sqlite_column_is_drawn_as_what_it_stored() {
        let kind = |data_type, storage, cells: &[&str]| {
            let cells: Vec<_> = cells.iter().map(|cell| Some(*cell)).collect();
            let mut result = column(data_type, None, &cells);
            result.columns[0].storage = Some(storage);
            read_column(&result, 0).kind
        };
        let digits = ["10", "9", "x"];
        for data_type in [Some("STRING"), Some("DATETIME"), None] {
            assert_eq!(
                kind(data_type, DbStorage::Numbers, &digits[..2]),
                ColumnKind::Number
            );
            assert_eq!(
                kind(data_type, DbStorage::Texts, &digits[..2]),
                ColumnKind::Text
            );
        }
        assert_eq!(
            kind(Some("BOOLEAN"), DbStorage::Numbers, &["0", "1"]),
            ColumnKind::Text
        );
        assert_eq!(
            kind(Some("NUMERIC"), DbStorage::Mixed, &digits),
            ColumnKind::Number
        );
        assert_eq!(
            kind(Some("TEXT"), DbStorage::Mixed, &digits),
            ColumnKind::Text
        );
    }

    /// The numbers stay numbers, and the text has no place on their axis.
    #[test]
    fn a_stray_text_keeps_its_column_a_number() {
        let cells = [Some("42"), Some("not a number"), None, Some("1.5")];
        let result = column(Some("NUMERIC"), None, &cells);
        let ColumnCells { kind, keys } = read_column(&result, 0);
        assert_eq!(kind, ColumnKind::Number);
        assert_eq!(keys[1], Some(CellKey::Text("not a number")));
        assert!(keys[3] < keys[0], "{keys:?}");
        assert_eq!(keys[2], None);
    }

    #[test]
    fn a_date_that_is_none_sorts_where_the_engine_puts_it() {
        let cells = ["infinity", "2024-03-01", "0000-00-00", "2025-01-01"];
        let result = column(Some("DATE"), None, &cells.map(Some));
        assert_eq!(read_column(&result, 0).kind, ColumnKind::Time);
        let mut keys = read_order(&result, 0).unwrap();
        keys.sort();
        assert_eq!(keys[0], Some(CellKey::BeforeTime));
        assert_eq!(keys[3], Some(CellKey::AfterTime));
    }
}
