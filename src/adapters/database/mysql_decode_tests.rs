//! MySQL binary values, read from the bytes the protocol really sends.
use super::*;
use crate::domain::types::database::DbEncoding;

/// The text of a value that is no number.
fn text(type_name: &str, bytes: &[u8]) -> String {
    match read(type_name, bytes) {
        CellValue::Text(text) => text,
        other => panic!("{type_name}: {other:?} is no text"),
    }
}

/// The digits of a number.
fn number(type_name: &str, bytes: &[u8]) -> String {
    match read(type_name, bytes) {
        CellValue::Number(digits) => digits,
        other => panic!("{type_name}: {other:?} is no number"),
    }
}

fn read(type_name: &str, bytes: &[u8]) -> CellValue {
    let cell = decode(type_name, bytes).unwrap_or_else(|error| panic!("{type_name}: {error:?}"));
    assert_eq!(cell.encoding, None, "{type_name}");
    cell.value
}

/// A temporal value as the protocol sends it: a length byte, then the payload.
fn packed(payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![payload.len() as u8];
    bytes.extend(payload);
    bytes
}

fn date_payload(year: u16, month: u8, day: u8) -> Vec<u8> {
    let mut bytes = year.to_le_bytes().to_vec();
    bytes.extend([month, day]);
    bytes
}

#[test]
fn db_mysql_integers_are_little_endian_and_keep_their_sign() {
    assert_eq!(number("TINYINT", &[0xff]), "-1");
    assert_eq!(number("TINYINT UNSIGNED", &[0xff]), "255");
    assert_eq!(number("SMALLINT", &(-2i16).to_le_bytes()), "-2");
    assert_eq!(number("INT", &(-3i32).to_le_bytes()), "-3");
    assert_eq!(
        number("BIGINT", &i64::MIN.to_le_bytes()),
        "-9223372036854775808"
    );
    assert_eq!(
        number("BIGINT UNSIGNED", &u64::MAX.to_le_bytes()),
        "18446744073709551615",
        "the largest unsigned integer survives as digits"
    );
    // sqlx names a TINYINT(1) BOOLEAN; MySQL stores and prints 0 and 1.
    assert_eq!(number("BOOLEAN", &[1]), "1");
    assert_eq!(number("YEAR", &2026u16.to_le_bytes()), "2026");
    assert_eq!(number("BIT", &[0x01, 0x00]), "256", "BIT is big-endian");
}

#[test]
fn db_mysql_decimal_json_and_text_arrive_as_the_server_printed_them() {
    assert_eq!(
        number("DECIMAL", b"12345678901234567890.123456789"),
        "12345678901234567890.123456789",
        "a DECIMAL is never routed through a float"
    );
    // `ZEROFILL` pads with zeros, and JSON has no number that begins with one.
    for (sent, digits) in [("000042.50", "42.50"), ("000.50", "0.50"), ("000", "0")] {
        assert_eq!(number("DECIMAL", sent.as_bytes()), digits);
    }
    assert_eq!(number("DECIMAL", b"-0.50"), "-0.50");
    assert_eq!(text("VARCHAR", b"42"), "42", "a text of digits is a text");
    assert_eq!(text("JSON", br#"{"a": 1}"#), r#"{"a": 1}"#);
    assert_eq!(text("VARCHAR", "日本語".as_bytes()), "日本語");
    assert_eq!(text("TEXT", b""), "");
    assert_eq!(text("ENUM", b"open"), "open");
    for size in ["TINYTEXT", "MEDIUMTEXT", "LONGTEXT"] {
        assert_eq!(text(size, b"long"), "long");
    }
    assert_eq!(number("FLOAT", &0.1f32.to_le_bytes()), "0.1");
    assert_eq!(number("DOUBLE", &0.1f64.to_le_bytes()), "0.1");
    for size in ["TINYBLOB", "BLOB", "MEDIUMBLOB", "LONGBLOB"] {
        let binary = decode(size, &[0, 1, 2]).unwrap();
        assert_eq!(binary.value, "AAEC".into());
        assert_eq!(binary.encoding, Some(DbEncoding::Base64));
    }
}

/// The protocol leaves out what is zero at the end, so the type and not the
/// length says whether there is a time to print.
#[test]
fn db_mysql_a_date_and_a_time_are_printed_whole() {
    let mut seconds = date_payload(2026, 9, 21);
    seconds.extend([12, 34, 56]);
    let mut micros = seconds.clone();
    micros.extend(500_000u32.to_le_bytes());
    let midnight = date_payload(2024, 1, 1);
    let no_day = date_payload(2024, 0, 0);
    for (type_name, payload, expected) in [
        ("DATE", &midnight, "2024-01-01"),
        ("DATE", &no_day, "2024-00-00"),
        ("DATE", &vec![], "0000-00-00"),
        ("DATETIME", &seconds, "2026-09-21 12:34:56"),
        ("DATETIME", &midnight, "2024-01-01 00:00:00"),
        ("DATETIME", &vec![], "0000-00-00 00:00:00"),
        ("TIMESTAMP", &micros, "2026-09-21 12:34:56.5"),
        ("TIMESTAMP", &midnight, "2024-01-01 00:00:00"),
    ] {
        assert_eq!(text(type_name, &packed(payload)), expected, "{type_name}");
    }
    // A payload the driver already unwrapped is read the same way.
    assert_eq!(text("DATE", &midnight), "2024-01-01");
    assert_eq!(text("DATETIME", &midnight), "2024-01-01 00:00:00");
}

#[test]
fn db_mysql_time_is_a_span_that_can_be_negative_and_pass_a_day() {
    let span = |negative: u8, days: u32, hour: u8, minute: u8, second: u8| {
        let mut bytes = vec![negative];
        bytes.extend(days.to_le_bytes());
        bytes.extend([hour, minute, second]);
        bytes
    };
    assert_eq!(text("TIME", &packed(&span(0, 0, 12, 0, 0))), "12:00:00");
    assert_eq!(
        text("TIME", &packed(&span(0, 2, 3, 0, 0))),
        "51:00:00",
        "two days and three hours is 51 hours, not a clock time"
    );
    assert_eq!(text("TIME", &packed(&span(1, 0, 1, 2, 3))), "-01:02:03");
    assert_eq!(text("TIME", &packed(&[])), "00:00:00");
}

#[test]
fn db_mysql_says_which_values_it_cannot_read_instead_of_returning_nothing() {
    assert_eq!(decode("GEOMETRY", &[0; 4]), Err(DecodeError::Unsupported));
    assert_eq!(decode("INT", &[0, 1]), Err(DecodeError::Unreadable));
    assert_eq!(decode("DOUBLE", &[0; 4]), Err(DecodeError::Unreadable));
    assert_eq!(decode("TEXT", &[0xff, 0xfe]), Err(DecodeError::Unreadable));
    assert_eq!(decode("DATE", &[9, 9, 9]), Err(DecodeError::Unreadable));
    assert_eq!(decode("TIME", &[1, 2, 3]), Err(DecodeError::Unreadable));
}
