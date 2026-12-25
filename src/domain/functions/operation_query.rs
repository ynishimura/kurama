//! A `-P` value of a query parameter as the pairs of the query string, an
//! object in the style the description names for its parameter.

use serde_json::Value;
use url::form_urlencoded::byte_serialize;

use crate::domain::types::api_spec::{ObjectStyle, Parameter, scalar_text};

/// The encoded `name=value` pairs `value` makes. An object is typed as JSON,
/// and what the styles have no form for is refused.
pub fn write_query_pairs(parameter: &Parameter, value: &str) -> Result<Vec<String>, String> {
    let name = &parameter.name;
    let as_typed = || Ok(vec![pair(name, value)]);
    let Some(style) = parameter.object_style else {
        return as_typed();
    };
    let Ok(Value::Object(properties)) = serde_json::from_str(value) else {
        if parameter.schema.is_one_of_several() {
            return as_typed();
        }
        return Err("the value is not a JSON object, such as {\"key\": 1}".into());
    };
    let mut scalars = Vec::new();
    for (key, value) in &properties {
        if value.is_array() || value.is_object() || value.is_null() {
            return Err(format!(
                "{key:?} is a list, an object or null, which a query has no form for"
            ));
        }
        scalars.push((key, scalar_text(value)));
    }
    Ok(match style {
        ObjectStyle::Properties => scalars
            .iter()
            .map(|(key, value)| pair(key, value))
            .collect(),
        ObjectStyle::Brackets => scalars
            .iter()
            .map(|(key, value)| pair(&format!("{name}[{key}]"), value))
            .collect(),
        ObjectStyle::Joined(delimiter) => {
            let parts: Vec<String> = scalars
                .iter()
                .flat_map(|(key, value)| [encode(key), encode(value)])
                .collect();
            vec![format!("{}={}", encode(name), parts.join(delimiter))]
        }
    })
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

    fn created(object_style: Option<ObjectStyle>) -> Parameter {
        Parameter {
            name: "created".into(),
            location: ParameterLocation::Query,
            required: false,
            schema: Schema {
                type_name: "object".into(),
                ..Schema::default()
            },
            object_style,
            description: None,
        }
    }

    #[test]
    fn an_object_is_written_in_the_style_of_its_parameter() {
        let value = r#"{"gte": 1, "lt": "a b", "open": true}"#;
        for (style, pairs) in [
            (
                ObjectStyle::Properties,
                &["gte=1", "lt=a+b", "open=true"][..],
            ),
            (
                ObjectStyle::Brackets,
                &[
                    "created%5Bgte%5D=1",
                    "created%5Blt%5D=a+b",
                    "created%5Bopen%5D=true",
                ],
            ),
            (
                ObjectStyle::Joined(","),
                &["created=gte,1,lt,a+b,open,true"],
            ),
            (
                ObjectStyle::Joined("%7C"),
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
        let mut parameter = created(Some(ObjectStyle::Brackets));
        parameter.schema.limitations = vec![SchemaLimitation::FirstAlternativeOnly {
            keyword: "anyOf",
            alternatives: 2,
        }];
        assert_eq!(
            write_query_pairs(&parameter, "1700000000").unwrap(),
            ["created=1700000000"]
        );
    }

    #[test]
    fn what_no_style_has_a_form_for_is_refused() {
        let parameter = created(Some(ObjectStyle::Brackets));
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
