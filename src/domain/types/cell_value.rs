//! One value of a query's result, as `kurama db` and `kurama data` print it:
//! a number is a JSON number and keeps every digit the engine printed.
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::{Deserialize, Deserializer, Error as _};
use serde::ser::{Error as _, Serialize, Serializer};
use serde_json::{Value, value::RawValue};
use std::borrow::Cow;

/// `serde_json::Value` has no place for a number of 38 digits, and jq takes a
/// string for larger than any number, so a number is kept as its digits and
/// written as them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CellValue {
    Null,
    Bool(bool),
    /// The text of a JSON number; [`CellValue::number`] checks that it is one.
    Number(String),
    Text(String),
}

impl CellValue {
    /// The number an engine printed. `NaN` and an infinity, which JSON has no
    /// number for, stay the words they were printed as.
    pub fn number(text: String) -> Self {
        let is_number = text.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            && serde_json::from_str::<&RawValue>(&text).is_ok();
        if is_number {
            Self::Number(text)
        } else {
            Self::Text(text)
        }
    }

    /// The text the engine printed, `None` for NULL.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Null => None,
            Self::Bool(true) => Some("true"),
            Self::Bool(false) => Some("false"),
            Self::Number(text) | Self::Text(text) => Some(text),
        }
    }
}

impl From<bool> for CellValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for CellValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}

impl From<String> for CellValue {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<Option<String>> for CellValue {
    fn from(text: Option<String>) -> Self {
        text.map_or(Self::Null, Self::Text)
    }
}

/// A document kurama prints as a table; a list or an object is its JSON text.
impl From<Value> for CellValue {
    fn from(value: Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(value),
            Value::String(text) => Self::Text(text),
            Value::Number(number) => Self::Number(number.to_string()),
            Value::Array(_) | Value::Object(_) => Self::Text(value.to_string()),
        }
    }
}

impl Serialize for CellValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_none(),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Number(digits) => serde_json::from_str::<&RawValue>(digits)
                .map_err(S::Error::custom)?
                .serialize(serializer),
            Self::Text(text) => serializer.serialize_str(text),
        }
    }
}

impl<'de> Deserialize<'de> for CellValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let json = <&RawValue>::deserialize(deserializer)?.get();
        Ok(match json {
            "null" => Self::Null,
            "true" => Self::Bool(true),
            "false" => Self::Bool(false),
            _ if json.starts_with('"') => {
                Self::Text(serde_json::from_str(json).map_err(D::Error::custom)?)
            }
            _ => Self::Number(json.to_owned()),
        })
    }
}

impl JsonSchema for CellValue {
    fn schema_name() -> Cow<'static, str> {
        "CellValue".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": ["string", "number", "boolean", "null"] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_cell_value_a_number_is_written_with_the_digits_it_came_with() {
        for digits in [
            "0",
            "-0.0",
            "42.00",
            "1e16",
            "1.7976931348623157e308",
            "18446744073709551615",
            "-12345678901234567890123456789012345678",
            "0.00000000000000000000000000000000000001",
        ] {
            let cell = CellValue::number(digits.to_owned());
            assert_eq!(cell, CellValue::Number(digits.to_owned()));
            assert_eq!(serde_json::to_string(&cell).unwrap(), digits);
            assert_eq!(serde_json::from_str::<CellValue>(digits).unwrap(), cell);
            assert_eq!(cell.as_str(), Some(digits));
        }
        // More digits than a float has a place for.
        let long = "9".repeat(400);
        assert_eq!(
            CellValue::number(long.clone()),
            CellValue::Number(long.clone())
        );
    }

    #[test]
    fn db_cell_value_what_json_has_no_number_for_stays_a_string() {
        for text in [
            "NaN",
            "inf",
            "-inf",
            "Infinity",
            "-Infinity",
            "",
            "-",
            "+1",
            ".5",
            "007",
            "1.",
            "true",
            "null",
            "\"1\"",
        ] {
            assert_eq!(CellValue::number(text.to_owned()), text.into(), "{text}");
        }
        assert_eq!(
            serde_json::to_string(&CellValue::number("NaN".to_owned())).unwrap(),
            "\"NaN\""
        );
    }

    #[test]
    fn db_cell_value_reads_back_what_it_wrote() {
        let row = r#"[null,true,false,"a\"\n日本語","42",42]"#;
        let cells: Vec<CellValue> = serde_json::from_str(row).unwrap();
        assert_eq!(cells[4], "42".into());
        assert_eq!(cells[5], CellValue::Number("42".to_owned()));
        assert_eq!(cells[3].as_str(), Some("a\"\n日本語"));
        assert_eq!(cells[0].as_str(), None);
        assert_eq!(cells[1].as_str(), Some("true"));
        assert_eq!(serde_json::to_string(&cells).unwrap(), row);
    }
}
