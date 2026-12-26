//! What the `-P` values of one parameter are in the request: the pairs of the
//! query string, an object or a list in the style the description names, or
//! the text of a path or header parameter; and whether they fit its schema.

use std::fmt;

use percent_encoding::percent_decode_str;
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::json;
use serde_json::value::RawValue;
use url::form_urlencoded::byte_serialize;

use crate::domain::types::api_spec::{
    ANY_TYPE, Parameter, ParameterLocation, Schema, ValueStyle, scalar_text,
};

/// A value that the query has no form for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnwritableValue {
    pub message: String,
    /// What its pair is called in a query written by hand, encoded.
    pub query_name: String,
}

/// Why a value is refused, and the property of an object it is about.
pub(super) struct Refusal {
    pub(super) message: String,
    key: Option<String>,
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self { message, key: None }
    }
}

/// A value as it is typed: JSON where the parameter takes an object or a
/// list. Its parts stay the text they are, so a number keeps its digits.
enum TypedValue {
    Text,
    List(Vec<Box<RawValue>>),
    Object(Vec<(String, Box<RawValue>)>),
}

/// The encoded `name=value` pairs of all the values of a query parameter.
/// What its style has no form for is refused.
pub fn write_query_pairs(
    parameter: &Parameter,
    values: &[&str],
) -> Result<Vec<String>, UnwritableValue> {
    write_pairs(parameter, values).map_err(|Refusal { message, key }| UnwritableValue {
        message,
        query_name: query_name(parameter, key.as_deref()),
    })
}

fn write_pairs(parameter: &Parameter, values: &[&str]) -> Result<Vec<String>, Refusal> {
    let Parameter { name, schema, .. } = parameter;
    let Some(style) = parameter.style else {
        return Ok(values.iter().map(|value| pair(name, value)).collect());
    };
    let mut is_list = takes_only(schema, "array") || (values.len() > 1 && schema.takes("array"));
    let mut pairs = Vec::new();
    let mut items = Vec::new();
    for value in values {
        match read_value(parameter, value)? {
            TypedValue::Object(properties) => pairs.extend(write_object(name, style, &properties)?),
            _ if takes_only(schema, "object") => {
                let message = "the value is not a JSON object, such as {\"key\": 1}";
                return Err(message.to_string().into());
            }
            TypedValue::List(list) => {
                is_list = true;
                items.extend(read_items(&list)?);
            }
            TypedValue::Text => items.push(value.to_string()),
        }
    }
    let repeated = match style {
        ValueStyle::Joined(delimiter) if is_list && !items.is_empty() => {
            pairs.push(joined(name, delimiter, items.iter()));
            return Ok(pairs);
        }
        ValueStyle::Brackets if is_list => list_name(name),
        _ => name.clone(),
    };
    pairs.extend(items.iter().map(|item| pair(&repeated, item)));
    Ok(pairs)
}

fn takes_only(schema: &Schema, type_name: &str) -> bool {
    schema.type_name == type_name && !schema.is_one_of_several()
}

/// `tags[]`, which a description may have as the name.
pub(super) fn list_name(name: &str) -> String {
    format!("{}[]", name.trim_end_matches("[]"))
}

/// What the pair of a refused value is called: an object has pairs of its
/// properties, that of `key`, or one it requires, or its first.
fn query_name(parameter: &Parameter, key: Option<&str>) -> String {
    let Parameter { name, schema, .. } = parameter;
    if key.is_some() || takes_only(schema, "object") {
        let first = schema.properties.iter().find(|property| property.required);
        let first = first.or(schema.properties.first());
        let key = key.or(first.map(|property| property.name.as_str()));
        let key = key.map_or_else(|| "<key>".to_string(), encode);
        match parameter.style {
            Some(ValueStyle::Exploded) => return key,
            Some(ValueStyle::Brackets) => return format!("{}%5B{key}%5D", encode(name)),
            _ => {}
        }
    }
    match parameter.style {
        Some(ValueStyle::Brackets) if takes_only(schema, "array") => encode(&list_name(name)),
        _ => encode(name),
    }
}

/// The text of a path or header parameter: its one value, as it is typed.
pub fn read_plain_value<'v>(parameter: &Parameter, values: &[&'v str]) -> Result<&'v str, String> {
    let place = parameter.location.as_str();
    let [value] = values else {
        return Err(format!(
            "a {place} parameter takes one value, and -P gives it another"
        ));
    };
    let form = match parameter.style.map(|_| read_value(parameter, value)) {
        None => return Ok(value),
        Some(typed) => match typed? {
            TypedValue::Text => return Ok(value),
            TypedValue::List(_) => "a list as 1,2",
            TypedValue::Object(_) => "an object as key,1",
        },
    };
    Err(format!("a {place} parameter is no JSON: write {form}"))
}

/// The value as what the schema says it is. Where it says neither an object
/// nor a list, JSON is text like any other: of a parameter that takes a text,
/// or of one that nothing says the type of.
fn read_value(parameter: &Parameter, value: &str) -> Result<TypedValue, String> {
    let schema = &parameter.schema;
    let takes_text = |schema: &Schema| schema.takes("string") || schema.takes(ANY_TYPE);
    let is_written = |type_name: &str| {
        // `deepObject` is for nothing else, whatever the schema says.
        if parameter.style == Some(ValueStyle::Brackets) || schema.takes(type_name) {
            Ok(true)
        } else if takes_text(schema)
            || (schema.takes("array") && schema.items.as_deref().is_none_or(takes_text))
        {
            Ok(false)
        } else {
            Err(format!("the parameter takes no JSON {type_name}"))
        }
    };
    if let Ok(Properties(properties)) = serde_json::from_str(value)
        && is_written("object")?
    {
        return Ok(TypedValue::Object(properties));
    }
    if let Ok(items) = serde_json::from_str(value)
        && is_written("array")?
    {
        return Ok(TypedValue::List(items));
    }
    Ok(TypedValue::Text)
}

pub(super) fn write_object(
    name: &str,
    style: ValueStyle,
    properties: &[(String, Box<RawValue>)],
) -> Result<Vec<String>, Refusal> {
    if properties.is_empty() {
        let message = "{} is empty, which name=value pairs have no form for";
        return Err(message.to_string().into());
    }
    let mut texts: Vec<(&String, String)> = Vec::new();
    for (key, value) in properties {
        let refuse = |message| Refusal {
            message,
            key: Some(key.clone()),
        };
        if texts.iter().any(|(known, _)| *known == key) {
            return Err(refuse(format!("{key:?} is in the object twice")));
        }
        texts.push((key, scalar(value, &format!("{key:?}")).map_err(refuse)?));
    }
    Ok(match style {
        ValueStyle::Exploded => texts.iter().map(|(key, value)| pair(key, value)).collect(),
        ValueStyle::Brackets => texts
            .iter()
            .map(|(key, value)| pair(&format!("{name}[{key}]"), value))
            .collect(),
        ValueStyle::Joined(delimiter) => {
            let parts = texts.iter().flat_map(|(key, value)| [*key, value]);
            vec![joined(name, delimiter, parts)]
        }
    })
}

pub(super) fn read_items(list: &[Box<RawValue>]) -> Result<Vec<String>, String> {
    if list.is_empty() {
        return Err("[] is empty, which name=value pairs have no form for".into());
    }
    list.iter()
        .enumerate()
        .map(|(index, item)| scalar(item, &format!("item {}", index + 1)))
        .collect()
}

/// The text of a string, a number or a boolean; `place` is where it stands.
pub(super) fn scalar(value: &RawValue, place: &str) -> Result<String, String> {
    let text = value.get();
    if text.starts_with(['[', '{', 'n']) {
        return Err(format!(
            "{place} is a list, an object or null, which name=value pairs have no form for"
        ));
    }
    if text.starts_with('"') {
        return serde_json::from_str(text).map_err(|error| format!("{place}: {error}"));
    }
    Ok(text.to_string())
}

pub(super) fn joined<'a>(
    name: &str,
    delimiter: &str,
    parts: impl Iterator<Item = &'a String>,
) -> String {
    let parts: Vec<String> = parts.map(|part| encode(part)).collect();
    format!("{}={}", encode(name), parts.join(delimiter))
}

pub(super) fn pair(name: &str, value: &str) -> String {
    format!("{}={}", encode(name), encode(value))
}

fn encode(text: &str) -> String {
    byte_serialize(text.as_bytes()).collect()
}

/// Whether a `-P` value fits its parameter: `validate_value`, and each item of
/// a list the enum of the items.
pub fn validate_parameter(parameter: &Parameter, value: &str) -> Result<(), String> {
    let schema = &parameter.schema;
    validate_value(schema, value)?;
    let items = match schema.items.as_deref() {
        Some(items) if takes_only(schema, "array") && !is_null(schema, value) => items,
        _ => return Ok(()),
    };
    if let Ok(list) = serde_json::from_str::<Vec<Box<RawValue>>>(value) {
        let mut texts = list.iter().filter_map(|item| scalar(item, "").ok());
        return texts.try_for_each(|text| validate_enum(items, &text));
    }
    let check = |texts: &[&str]| texts.iter().try_for_each(|text| validate_enum(items, text));
    // An item can have the delimiter in it: `sort=name,asc`.
    let checked = check(&[value]).or_else(|_| check(&split_items(parameter, value)));
    checked.map_err(|message| {
        let parts: Vec<&str> = value.split(',').map(str::trim).collect();
        match check(&parts) {
            Ok(()) if parameter.location == ParameterLocation::Query => {
                format!("{message}; write several as {}", json!(parts))
            }
            _ => message,
        }
    })
}

/// The items of a list written as plain text: with the delimiter of its style,
/// and one item where each has a pair of its own. Blanks after the commas of a
/// header are no part of them.
fn split_items<'v>(parameter: &Parameter, value: &'v str) -> Vec<&'v str> {
    let Some(ValueStyle::Joined(delimiter)) = parameter.style else {
        return vec![value];
    };
    let delimiter = percent_decode_str(delimiter).decode_utf8_lossy();
    let items = value.split(&*delimiter);
    match parameter.location {
        ParameterLocation::Header => items.map(str::trim).collect(),
        ParameterLocation::Path | ParameterLocation::Query => items.collect(),
    }
}

/// Whether `value` (as typed on the command line) fits the type and the enum
/// of the schema, as far as the reduced schema knows them.
pub fn validate_value(schema: &Schema, value: &str) -> Result<(), String> {
    if schema.is_one_of_several() || is_null(schema, value) {
        return Ok(());
    }
    if !schema.enum_values.is_empty() {
        return validate_enum(schema, value);
    }
    match schema.type_name.as_str() {
        "integer" if !is_integer(value) => Err(format!("{value:?} is not an integer")),
        "number" if value.parse::<f64>().is_err() => Err(format!("{value:?} is not a number")),
        "boolean" if value != "true" && value != "false" => {
            Err(format!("{value:?} is not true or false"))
        }
        _ => Ok(()),
    }
}

/// Whether the text has the form of an integer, however long: the server knows
/// how many bits it takes.
fn is_integer(value: &str) -> bool {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_null(schema: &Schema, value: &str) -> bool {
    value == "null" && schema.takes("null")
}

fn validate_enum(schema: &Schema, value: &str) -> Result<(), String> {
    let allowed: Vec<String> = schema.known_values().iter().map(scalar_text).collect();
    if allowed.is_empty() || allowed.iter().any(|candidate| candidate == value) {
        return Ok(());
    }
    Err(format!("{value:?} is not one of {}", allowed.join(", ")))
}

/// The properties of a JSON object in their order, a repeated one too.
pub(super) struct Properties(pub(super) Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Properties {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReadProperties;
        impl<'de> Visitor<'de> for ReadProperties {
            type Value = Properties;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Properties, A::Error> {
                let mut properties = Vec::new();
                while let Some(property) = map.next_entry()? {
                    properties.push(property);
                }
                Ok(Properties(properties))
            }
        }
        deserializer.deserialize_map(ReadProperties)
    }
}

#[cfg(test)]
#[path = "parameter_value_tests.rs"]
mod tests;
