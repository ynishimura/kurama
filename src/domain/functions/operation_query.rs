//! A `-P` value of a query parameter as the pairs of the query string, an
//! object or a list in the style the description names for its parameter.

use serde_json::{Map, Value};
use url::form_urlencoded::byte_serialize;

use crate::domain::types::api_spec::{Parameter, QueryStyle, scalar_text};

/// The encoded `name=value` pairs `value` makes. An object and a list are
/// typed as JSON, and what the styles have no form for is refused.
pub fn write_query_pairs(parameter: &Parameter, value: &str) -> Result<Vec<String>, String> {
    let Parameter { name, schema, .. } = parameter;
    let as_typed = vec![pair(name, value)];
    let Some(style) = parameter.query_style else {
        return Ok(as_typed);
    };
    match serde_json::from_str(value) {
        Ok(Value::Object(properties)) if schema.takes("object") => {
            write_object(name, style, &properties)
        }
        Ok(Value::Array(items)) if schema.takes("array") => write_list(name, style, &items),
        _ if schema.type_name == "object" && !schema.is_one_of_several() => {
            Err("the value is not a JSON object, such as {\"key\": 1}".into())
        }
        _ => Ok(as_typed),
    }
}

fn write_object(
    name: &str,
    style: QueryStyle,
    properties: &Map<String, Value>,
) -> Result<Vec<String>, String> {
    if properties.is_empty() {
        return Err("{} is empty, which a query has no form for".into());
    }
    let scalars = properties
        .iter()
        .map(|(key, value)| Ok((key, scalar(value, &format!("{key:?}"))?)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(match style {
        QueryStyle::Exploded => scalars
            .iter()
            .map(|(key, value)| pair(key, value))
            .collect(),
        QueryStyle::Brackets => scalars
            .iter()
            .map(|(key, value)| pair(&format!("{name}[{key}]"), value))
            .collect(),
        QueryStyle::Joined(delimiter) => {
            let parts = scalars.iter().flat_map(|(key, value)| [*key, value]);
            vec![joined(name, delimiter, parts)]
        }
    })
}

fn write_list(name: &str, style: QueryStyle, items: &[Value]) -> Result<Vec<String>, String> {
    if items.is_empty() {
        return Err("[] is empty, which a query has no form for".into());
    }
    let scalars = items
        .iter()
        .enumerate()
        .map(|(index, item)| scalar(item, &format!("item {}", index + 1)))
        .collect::<Result<Vec<_>, String>>()?;
    Ok(match style {
        QueryStyle::Exploded | QueryStyle::Brackets => {
            scalars.iter().map(|value| pair(name, value)).collect()
        }
        QueryStyle::Joined(delimiter) => vec![joined(name, delimiter, scalars.iter())],
    })
}

/// The text of a string, a number or a boolean; `place` is where it stands.
fn scalar(value: &Value, place: &str) -> Result<String, String> {
    match value {
        Value::Array(_) | Value::Object(_) | Value::Null => Err(format!(
            "{place} is a list, an object or null, which a query has no form for"
        )),
        scalar => Ok(scalar_text(scalar)),
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::api_spec::{ParameterLocation, Schema, SchemaLimitation};

    fn parameter(name: &str, type_name: &str, query_style: Option<QueryStyle>) -> Parameter {
        Parameter {
            name: name.into(),
            location: ParameterLocation::Query,
            required: false,
            schema: Schema {
                type_name: type_name.into(),
                ..Schema::default()
            },
            query_style,
            description: None,
        }
    }

    fn created(query_style: Option<QueryStyle>) -> Parameter {
        parameter("created", "object", query_style)
    }

    #[test]
    fn a_list_is_written_in_the_style_of_its_parameter() {
        let value = r#"["a b", 1, true]"#;
        for (style, pairs) in [
            (
                QueryStyle::Exploded,
                &["tags=a+b", "tags=1", "tags=true"][..],
            ),
            (QueryStyle::Brackets, &["tags=a+b", "tags=1", "tags=true"]),
            (QueryStyle::Joined(","), &["tags=a+b,1,true"]),
            (QueryStyle::Joined("%20"), &["tags=a+b%201%20true"]),
        ] {
            assert_eq!(
                write_query_pairs(&parameter("tags", "array", Some(style)), value).unwrap(),
                pairs,
                "{style:?}"
            );
        }
    }

    /// It would be left out of the query, and the call made without it.
    #[test]
    fn an_empty_list_or_object_is_refused() {
        for style in [
            QueryStyle::Exploded,
            QueryStyle::Brackets,
            QueryStyle::Joined(","),
        ] {
            for (parameter, value) in [
                (parameter("tags", "array", Some(style)), "[]"),
                (created(Some(style)), "{}"),
            ] {
                assert_eq!(
                    write_query_pairs(&parameter, value),
                    Err(format!("{value} is empty, which a query has no form for")),
                    "{style:?}"
                );
            }
        }
    }

    #[test]
    fn a_value_that_is_no_list_is_one_of_it() {
        let tags = parameter("tags", "array", Some(QueryStyle::Joined(",")));
        for (value, pair) in [
            ("a", "tags=a"),
            ("a,b", "tags=a%2Cb"),
            ("5", "tags=5"),
            ("[a]", "tags=%5Ba%5D"),
            (r#"{"a":1}"#, "tags=%7B%22a%22%3A1%7D"),
        ] {
            assert_eq!(write_query_pairs(&tags, value).unwrap(), [pair]);
        }
        assert_eq!(
            write_query_pairs(&tags, r#"["a", ["b"]]"#),
            Err("item 2 is a list, an object or null, which a query has no form for".to_string())
        );
    }

    #[test]
    fn an_object_is_written_in_the_style_of_its_parameter() {
        let value = r#"{"gte": 1, "lt": "a b", "open": true}"#;
        for (style, pairs) in [
            (QueryStyle::Exploded, &["gte=1", "lt=a+b", "open=true"][..]),
            (
                QueryStyle::Brackets,
                &[
                    "created%5Bgte%5D=1",
                    "created%5Blt%5D=a+b",
                    "created%5Bopen%5D=true",
                ],
            ),
            (QueryStyle::Joined(","), &["created=gte,1,lt,a+b,open,true"]),
            (
                QueryStyle::Joined("%7C"),
                &["created=gte%7C1%7Clt%7Ca+b%7Copen%7Ctrue"],
            ),
        ] {
            assert_eq!(
                write_query_pairs(&created(Some(style)), value).unwrap(),
                pairs,
                "{style:?}"
            );
        }
    }

    #[test]
    fn a_parameter_that_takes_no_object_is_sent_as_typed() {
        assert_eq!(
            write_query_pairs(&created(None), r#"{"a":1}"#).unwrap(),
            ["created=%7B%22a%22%3A1%7D"],
            "the description says JSON, or a string"
        );
    }

    /// `created` of Stripe is a range or a time.
    #[test]
    fn a_value_of_another_alternative_is_sent_as_typed() {
        let mut parameter = created(Some(QueryStyle::Brackets));
        parameter.schema.limitations = vec![SchemaLimitation::FirstAlternativeOnly {
            keyword: "anyOf",
            alternatives: 2,
            types: vec!["integer".into()],
        }];
        assert_eq!(
            write_query_pairs(&parameter, "1700000000").unwrap(),
            ["created=1700000000"]
        );
    }

    #[test]
    fn what_no_style_has_a_form_for_is_refused() {
        let parameter = created(Some(QueryStyle::Brackets));
        for (value, message) in [
            ("5", "the value is not a JSON object, such as {\"key\": 1}"),
            (
                "gte=5",
                "the value is not a JSON object, such as {\"key\": 1}",
            ),
            (
                r#"{"gte": 1, "in": [1, 2]}"#,
                "\"in\" is a list, an object or null, which a query has no form for",
            ),
        ] {
            assert_eq!(
                write_query_pairs(&parameter, value),
                Err(message.to_string())
            );
        }
    }
}
