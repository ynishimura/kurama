//! What the `-P` values of one parameter are in the request: the pairs of the
//! query string, an object or a list in the style the description names, or
//! the text of a path or header parameter.

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use url::form_urlencoded::byte_serialize;

use crate::domain::types::api_spec::{Parameter, ValueStyle};

/// A value as it is typed: JSON where the parameter takes an object or a
/// list. Its parts stay the text they are, so a number keeps its digits.
enum TypedValue {
    Text,
    List(Vec<Box<RawValue>>),
    Object(Vec<(String, Box<RawValue>)>),
}

/// The encoded `name=value` pairs of all the values of a query parameter.
/// What its style has no form for is refused.
pub fn write_query_pairs(parameter: &Parameter, values: &[&str]) -> Result<Vec<String>, String> {
    let Parameter { name, schema, .. } = parameter;
    let Some(style) = parameter.style else {
        return Ok(values.iter().map(|value| pair(name, value)).collect());
    };
    let takes_only = |type_name| schema.type_name == type_name && !schema.is_one_of_several();
    let mut is_list = takes_only("array") || (values.len() > 1 && schema.takes("array"));
    let mut pairs = Vec::new();
    let mut items = Vec::new();
    for value in values {
        match read_value(parameter, value)? {
            TypedValue::Object(properties) => pairs.extend(write_object(name, style, &properties)?),
            _ if takes_only("object") => {
                return Err("the value is not a JSON object, such as {\"key\": 1}".into());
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
        ValueStyle::Brackets if is_list => format!("{name}[]"),
        _ => name.clone(),
    };
    pairs.extend(items.iter().map(|item| pair(&repeated, item)));
    Ok(pairs)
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

fn read_value(parameter: &Parameter, value: &str) -> Result<TypedValue, String> {
    let schema = &parameter.schema;
    let is_written = |type_name: &str| {
        // `deepObject` is for nothing else, whatever the schema says.
        if parameter.style == Some(ValueStyle::Brackets) || schema.takes(type_name) {
            Ok(true)
        } else if schema.takes("string") {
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

fn write_object(
    name: &str,
    style: ValueStyle,
    properties: &[(String, Box<RawValue>)],
) -> Result<Vec<String>, String> {
    if properties.is_empty() {
        return Err("{} is empty, which a query has no form for".into());
    }
    let mut texts: Vec<(&String, String)> = Vec::new();
    for (key, value) in properties {
        if texts.iter().any(|(known, _)| *known == key) {
            return Err(format!("{key:?} is in the object twice"));
        }
        texts.push((key, scalar(value, &format!("{key:?}"))?));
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

fn read_items(list: &[Box<RawValue>]) -> Result<Vec<String>, String> {
    if list.is_empty() {
        return Err("[] is empty, which a query has no form for".into());
    }
    list.iter()
        .enumerate()
        .map(|(index, item)| scalar(item, &format!("item {}", index + 1)))
        .collect()
}

/// The text of a string, a number or a boolean; `place` is where it stands.
fn scalar(value: &RawValue, place: &str) -> Result<String, String> {
    let text = value.get();
    if text.starts_with(['[', '{', 'n']) {
        return Err(format!(
            "{place} is a list, an object or null, which a query has no form for"
        ));
    }
    Ok(serde_json::from_str(text).unwrap_or_else(|_| text.to_string()))
}

fn joined<'a>(name: &str, delimiter: &str, parts: impl Iterator<Item = &'a String>) -> String {
    let parts: Vec<String> = parts.map(|part| encode(part)).collect();
    format!("{}={}", encode(name), parts.join(delimiter))
}

fn pair(name: &str, value: &str) -> String {
    format!("{}={}", encode(name), encode(value))
}

fn encode(text: &str) -> String {
    byte_serialize(text.as_bytes()).collect()
}

/// The properties of a JSON object in their order, a repeated one too.
struct Properties(Vec<(String, Box<RawValue>)>);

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
mod tests {
    use super::*;
    use crate::domain::types::api_spec::{ParameterLocation, Schema, SchemaLimitation};

    const STYLES: [ValueStyle; 3] = [
        ValueStyle::Exploded,
        ValueStyle::Brackets,
        ValueStyle::Joined(","),
    ];

    fn parameter(name: &str, types: &[&str], style: Option<ValueStyle>) -> Parameter {
        let mut schema = Schema::default();
        schema.set_types(types.iter().map(|name| name.to_string()).collect());
        Parameter {
            name: name.into(),
            location: ParameterLocation::Query,
            required: false,
            schema,
            style,
            description: None,
        }
    }

    fn written(types: &[&str], style: ValueStyle, values: &[&str]) -> Result<String, String> {
        write_query_pairs(&parameter("p", types, Some(style)), values).map(|pairs| pairs.join("&"))
    }

    #[test]
    fn a_list_is_written_in_the_style_of_its_parameter() {
        for (style, query) in [
            (ValueStyle::Exploded, "p=a+b&p=1&p=true"),
            (ValueStyle::Brackets, "p%5B%5D=a+b&p%5B%5D=1&p%5B%5D=true"),
            (ValueStyle::Joined(","), "p=a+b,1,true"),
            (ValueStyle::Joined("%20"), "p=a+b%201%20true"),
        ] {
            for values in [
                &[r#"["a b", 1, true]"#][..],
                &["a b", "1", "true"],
                &["a b", "[1, true]"],
            ] {
                assert_eq!(
                    written(&["array"], style, values).unwrap(),
                    query,
                    "{style:?} {values:?}"
                );
            }
        }
    }

    #[test]
    fn an_object_is_written_in_the_style_of_its_parameter() {
        let value = r#"{"gte": 1, "lt": "a b", "open": true}"#;
        for (style, query) in [
            (ValueStyle::Exploded, "gte=1&lt=a+b&open=true"),
            (
                ValueStyle::Brackets,
                "p%5Bgte%5D=1&p%5Blt%5D=a+b&p%5Bopen%5D=true",
            ),
            (ValueStyle::Joined(","), "p=gte,1,lt,a+b,open,true"),
            (
                ValueStyle::Joined("%7C"),
                "p=gte%7C1%7Clt%7Ca+b%7Copen%7Ctrue",
            ),
        ] {
            assert_eq!(written(&["object"], style, &[value]).unwrap(), query);
        }
    }

    /// The number the server reads is the one that was typed.
    #[test]
    fn a_number_keeps_its_digits() {
        assert_eq!(
            written(
                &["array"],
                ValueStyle::Joined(","),
                &["[12345678901234567890123, 1.10, 1e2, -0, 1E400]"]
            )
            .unwrap(),
            "p=12345678901234567890123,1.10,1e2,-0,1E400"
        );
        assert_eq!(
            written(&["object"], ValueStyle::Exploded, &[r#"{"v": 1.10}"#]).unwrap(),
            "v=1.10"
        );
    }

    #[test]
    fn a_text_is_one_value_of_what_the_parameter_takes() {
        for (types, style, value, query) in [
            (&["array"][..], ValueStyle::Joined(","), "a,b", "p=a%2Cb"),
            (&["array"], ValueStyle::Joined(","), "[a]", "p=%5Ba%5D"),
            (&["array"], ValueStyle::Brackets, "a", "p%5B%5D=a"),
            (&["integer", "object"], ValueStyle::Brackets, "5", "p=5"),
            (&["integer", "array"], ValueStyle::Brackets, "5", "p=5"),
        ] {
            assert_eq!(written(types, style, &[value]).unwrap(), query, "{value}");
        }
        assert_eq!(
            written(&["string"], ValueStyle::Joined(","), &["a", "b"]).unwrap(),
            "p=a&p=b",
            "a parameter that takes no list repeats"
        );
    }

    /// JSON is no text of a query unless the description says so.
    #[test]
    fn an_object_or_a_list_is_written_wherever_the_schema_has_it() {
        let (object, list) = (r#"{"a":1}"#, "[1,2]");
        for types in [&[][..], &["string", "object", "array"]] {
            assert_eq!(
                written(types, ValueStyle::Exploded, &[object]).unwrap(),
                "a=1"
            );
            assert_eq!(
                written(types, ValueStyle::Exploded, &[list]).unwrap(),
                "p=1&p=2"
            );
        }
        for types in [&["string"][..], &["object"], &["integer"]] {
            assert_eq!(
                written(types, ValueStyle::Brackets, &[object]).unwrap(),
                "p%5Ba%5D=1",
                "deepObject {types:?}"
            );
        }
        assert_eq!(
            written(&["string"], ValueStyle::Exploded, &[object]).unwrap(),
            "p=%7B%22a%22%3A1%7D",
            "a string may look like JSON"
        );
        assert_eq!(
            write_query_pairs(&parameter("p", &["object"], None), &[object]).unwrap(),
            ["p=%7B%22a%22%3A1%7D"],
            "the description gives the text"
        );
    }

    #[test]
    fn what_no_style_has_a_form_for_is_refused() {
        let nested = "is a list, an object or null, which a query has no form for";
        let not_an_object = "the value is not a JSON object, such as {\"key\": 1}";
        for style in STYLES {
            for (type_name, value, message) in [
                ("array", "[]", "[] is empty, which a query has no form for"),
                ("object", "{}", "{} is empty, which a query has no form for"),
                ("array", r#"["a", ["b"]]"#, &format!("item 2 {nested}")),
                ("array", "[null]", &format!("item 1 {nested}")),
                (
                    "object",
                    r#"{"gte": 1, "in": [1, 2]}"#,
                    &format!("\"in\" {nested}"),
                ),
                (
                    "object",
                    r#"{"a": 1, "a": 2}"#,
                    "\"a\" is in the object twice",
                ),
                ("object", "gte=5", not_an_object),
            ] {
                assert_eq!(
                    written(&[type_name], style, &[value]),
                    Err(message.to_string()),
                    "{style:?} {value}"
                );
            }
        }
        for (type_name, style, value, message) in [
            (
                "array",
                ValueStyle::Exploded,
                r#"{"a":1}"#,
                "the parameter takes no JSON object",
            ),
            (
                "object",
                ValueStyle::Exploded,
                "[1]",
                "the parameter takes no JSON array",
            ),
            ("object", ValueStyle::Brackets, "[1]", not_an_object),
        ] {
            assert_eq!(
                written(&[type_name], style, &[value]),
                Err(message.to_string())
            );
        }
    }

    /// `created` of Stripe is a range or a time.
    #[test]
    fn an_alternative_left_out_counts() {
        let mut created = parameter("p", &["integer"], Some(ValueStyle::Exploded));
        created.schema.limitations = vec![SchemaLimitation::FirstAlternativeOnly {
            keyword: "anyOf",
            alternatives: 2,
            types: vec!["object".into()],
        }];
        for (value, query) in [("1700000000", "p=1700000000"), (r#"{"gte":1}"#, "gte=1")] {
            assert_eq!(write_query_pairs(&created, &[value]).unwrap(), [query]);
        }
    }

    #[test]
    fn a_path_or_header_parameter_is_one_plain_text() {
        let simple = |types: &[&str]| Parameter {
            location: ParameterLocation::Header,
            ..parameter("p", types, Some(ValueStyle::Joined(",")))
        };
        for (types, values, text) in [
            (&["array"][..], &["1,2"][..], Ok("1,2")),
            (&["object"], &["a,1"], Ok("a,1")),
            (&["string"], &["[1,2]"], Ok("[1,2]")),
            (
                &["array"],
                &["[1,2]"],
                Err("a header parameter is no JSON: write a list as 1,2"),
            ),
            (
                &["object"],
                &[r#"{"a":1}"#],
                Err("a header parameter is no JSON: write an object as key,1"),
            ),
            (
                &["string"],
                &["1", "2"],
                Err("a header parameter takes one value, and -P gives it another"),
            ),
        ] {
            assert_eq!(
                read_plain_value(&simple(types), values),
                text.map_err(str::to_string)
            );
        }
        let content = Parameter {
            style: None,
            ..simple(&["object"])
        };
        assert_eq!(
            read_plain_value(&content, &[r#"{"a":1}"#]),
            Ok(r#"{"a":1}"#)
        );
    }
}
