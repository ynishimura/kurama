//! MySQL binary values, as the server stored them.
//!
//! A prepared statement answers in the binary protocol: integers are
//! little-endian, temporal values are packed and length-prefixed, and DECIMAL
//! and JSON arrive as the text MySQL itself would print. A number is kept as
//! its digits, so a `BIGINT UNSIGNED` and a `DECIMAL(40,9)` keep every one.
use super::decode::DecodeError;
use super::rows::{Cell, is_too_long};
use super::server::driver_error;
use crate::adapters::config::DbEngine;
use crate::domain::types::CellValue;
use crate::domain::types::database::DbError;
use sqlx::mysql::{MySqlRow, MySqlTypeInfo};
use sqlx::{MySql, Row, Type, TypeInfo, ValueRef};

/// One cell, or nothing where it is longer than `room`.
pub(super) fn cell(
    row: &MySqlRow,
    index: usize,
    name: &str,
    room: usize,
) -> Result<Option<Cell>, DbError> {
    let raw = row
        .try_get_raw(index)
        .map_err(|error| driver_error(DbEngine::Mysql, error))?;
    let info = raw.type_info();
    let type_name = type_name(&info);
    // The raw bytes are not a public API on MySQL, but an unchecked decode to
    // `&[u8]` skips the type check and hands them over unchanged. It fails for
    // a NULL and nothing else; `is_null` also calls a zero date NULL.
    let Ok(bytes) = row.try_get_unchecked::<&[u8], _>(index) else {
        return Ok(Some(Cell::new(CellValue::Null)));
    };
    if is_too_long(bytes.len(), room) {
        return Ok(None);
    }
    decode(type_name, bytes)
        .map(Some)
        .map_err(|error| error.named(name, type_name))
}

/// The type of a column as MySQL means it. The driver tells text from bytes by
/// a flag the server also sets for every `_bin` collation, and calls a
/// TINYINT(1) BOOLEAN without a look at its sign.
pub(super) fn type_name(info: &MySqlTypeInfo) -> &str {
    let is_text = <String as Type<MySql>>::compatible(info);
    let is_unsigned = <u8 as Type<MySql>>::compatible(info);
    match info.name() {
        "BOOLEAN" if is_unsigned => "TINYINT UNSIGNED",
        "BINARY" if is_text => "CHAR",
        "VARBINARY" if is_text => "VARCHAR",
        "TINYBLOB" if is_text => "TINYTEXT",
        "BLOB" if is_text => "TEXT",
        "MEDIUMBLOB" if is_text => "MEDIUMTEXT",
        "LONGBLOB" if is_text => "LONGTEXT",
        name => name,
    }
}

fn decode(type_name: &str, bytes: &[u8]) -> Result<Cell, DecodeError> {
    let number = match type_name {
        // `BOOLEAN` is what sqlx calls a TINYINT(1); MySQL stores and prints 0
        // and 1, so that is what comes back.
        "BOOLEAN" | "TINYINT" => signed(bytes, 1)?,
        "SMALLINT" => signed(bytes, 2)?,
        "MEDIUMINT" | "INT" => signed(bytes, 4)?,
        "BIGINT" => signed(bytes, 8)?,
        "TINYINT UNSIGNED" => unsigned(bytes, 1)?,
        "SMALLINT UNSIGNED" | "YEAR" => unsigned(bytes, 2)?,
        "MEDIUMINT UNSIGNED" | "INT UNSIGNED" => unsigned(bytes, 4)?,
        "BIGINT UNSIGNED" => unsigned(bytes, 8)?,
        // A float keeps its own width: widening f32 to f64 invents digits.
        "FLOAT" => format!("{:?}", f32::from_le_bytes(fixed(bytes)?)),
        "DOUBLE" => format!("{:?}", f64::from_le_bytes(fixed(bytes)?)),
        // MySQL sends DECIMAL as the digits it stored, not as a float.
        "DECIMAL" => decimal(&utf8(bytes)?),
        // BIT is a big-endian bit string; its value is the number it holds.
        "BIT" => bit(bytes),
        _ => return other(type_name, bytes),
    };
    Ok(Cell::new(CellValue::number(number)))
}

fn other(type_name: &str, bytes: &[u8]) -> Result<Cell, DecodeError> {
    let text = match type_name {
        "VARCHAR" | "CHAR" | "TINYTEXT" | "TEXT" | "MEDIUMTEXT" | "LONGTEXT" | "JSON" | "ENUM"
        | "SET" => utf8(bytes)?,
        "DATE" => date(&packed::<11>(bytes, &[0, 4, 7, 11])?),
        "DATETIME" | "TIMESTAMP" => date_time(&packed(bytes, &[0, 4, 7, 11])?),
        "TIME" => time(&packed(bytes, &[0, 8, 12])?),
        "BINARY" | "VARBINARY" | "TINYBLOB" | "BLOB" | "MEDIUMBLOB" | "LONGBLOB" => {
            return Ok(Cell::bytes(bytes));
        }
        _ => return Err(DecodeError::Unsupported),
    };
    Ok(Cell::new(text.into()))
}

/// A `ZEROFILL` column is padded with zeros, which JSON has no number for.
fn decimal(text: &str) -> String {
    let digits = text.trim_start_matches('0');
    if digits.is_empty() || digits.starts_with('.') {
        format!("0{digits}")
    } else {
        digits.to_owned()
    }
}

fn fixed<const N: usize>(bytes: &[u8]) -> Result<[u8; N], DecodeError> {
    bytes.try_into().map_err(|_| DecodeError::Unreadable)
}

fn utf8(bytes: &[u8]) -> Result<String, DecodeError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| DecodeError::Unreadable)
}

/// A signed integer of `width` bytes, sign-extended to 64 bits.
fn signed(bytes: &[u8], width: usize) -> Result<String, DecodeError> {
    let value = little_endian(bytes, width)?;
    let shift = 64 - width * 8;
    Ok((((value << shift) as i64) >> shift).to_string())
}

fn unsigned(bytes: &[u8], width: usize) -> Result<String, DecodeError> {
    little_endian(bytes, width).map(|value| value.to_string())
}

fn little_endian(bytes: &[u8], width: usize) -> Result<u64, DecodeError> {
    if bytes.len() != width {
        return Err(DecodeError::Unreadable);
    }
    Ok(bytes.iter().enumerate().fold(0u64, |value, (index, byte)| {
        value | ((*byte as u64) << (index * 8))
    }))
}

fn bit(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(0u128, |value, byte| (value << 8) | *byte as u128)
        .to_string()
}

/// The packed parts of a temporal value, all of them. It is sent as a length
/// byte and that many bytes, or as the bytes on their own when the driver
/// already removed the length. MySQL leaves out the parts at the end that are
/// zero: the time of midnight, and all of a zero date.
fn packed<const N: usize>(bytes: &[u8], lengths: &[usize]) -> Result<[u8; N], DecodeError> {
    let sent = match bytes.split_first() {
        Some((length, rest)) if usize::from(*length) == rest.len() => rest,
        _ => bytes,
    };
    if !lengths.contains(&sent.len()) {
        return Err(DecodeError::Unreadable);
    }
    let mut parts = [0; N];
    parts[..sent.len()].copy_from_slice(sent);
    Ok(parts)
}

fn date(parts: &[u8; 11]) -> String {
    let year = u16::from_le_bytes([parts[0], parts[1]]);
    format!("{year:04}-{:02}-{:02}", parts[2], parts[3])
}

fn date_time(parts: &[u8; 11]) -> String {
    let micros = u32::from_le_bytes([parts[7], parts[8], parts[9], parts[10]]);
    format!(
        "{} {:02}:{:02}:{:02}{}",
        date(parts),
        parts[4],
        parts[5],
        parts[6],
        fraction(micros)
    )
}

/// `TIME` is a signed span, so it counts days and may pass 24 hours.
fn time(parts: &[u8; 12]) -> String {
    let sign = if parts[0] == 1 { "-" } else { "" };
    let days = u32::from_le_bytes([parts[1], parts[2], parts[3], parts[4]]);
    let hours = days * 24 + u32::from(parts[5]);
    let micros = u32::from_le_bytes([parts[8], parts[9], parts[10], parts[11]]);
    format!(
        "{sign}{hours:02}:{:02}:{:02}{}",
        parts[6],
        parts[7],
        fraction(micros)
    )
}

/// MySQL prints no decimal point when there is nothing after it.
fn fraction(micros: u32) -> String {
    if micros == 0 {
        return String::new();
    }
    format!(".{micros:06}").trim_end_matches('0').to_owned()
}

#[cfg(test)]
#[path = "mysql_decode_tests.rs"]
mod tests;
