//! The keywords of one JSON Schema object: which have a field of `Schema`,
//! which are no rule for a value, and what becomes of every other one.

use serde_json::{Map, Value};

use super::openapi::{sanitize_text, sanitize_value};
use super::schema_alternatives::COMBINATORS;
use crate::domain::types::api_spec::{Schema, SchemaLimitation};

/// The keywords with a field of `Schema` to go to.
pub(super) const READ: [&str; 15] = [
    "$ref",
    "type",
    "nullable",
    "enum",
    "const",
    "default",
    "example",
    "examples",
    "properties",
    "required",
    "items",
    "additionalProperties",
    "allOf",
    "oneOf",
    "anyOf",
];

/// The keywords that say nothing of which values are right.
const ANNOTATIONS: [&str; 15] = [
    "title",
    "description",
    "deprecated",
    "externalDocs",
    "xml",
    "discriminator",
    "id",
    "$id",
    "$schema",
    "$comment",
    "$anchor",
    "$defs",
    "definitions",
    "enumDescriptions",
    "enumDeprecated",
];

const REFERENCES: [&str; 3] = ["$ref", "$dynamicRef", "$recursiveRef"];

/// Every other keyword is a rule, one kurama does not know too: carried as the
/// document writes it, or named as not read where it points into the document.
pub(super) fn read_rules(schema: &mut Schema, object: &Map<String, Value>) {
    for (keyword, value) in object {
        let is_tuple = keyword == "items" && value.is_array();
        if (READ.contains(&keyword.as_str()) && !is_tuple)
            || ANNOTATIONS.contains(&keyword.as_str())
            || keyword.starts_with("x-")
        {
            continue;
        }
        if REFERENCES.contains(&keyword.as_str()) || has_reference(value) {
            schema.limitations.push(SchemaLimitation::KeywordNotRead {
                keyword: sanitize_text(keyword),
            });
        } else {
            schema
                .constraints
                .insert(sanitize_text(keyword), sanitize_value(value));
        }
    }
    // 3.0 has a flag on the limit where 3.1 has a limit of its own.
    for (limit, exclusive) in [
        ("minimum", "exclusiveMinimum"),
        ("maximum", "exclusiveMaximum"),
    ] {
        if let Some(Value::Bool(is_exclusive)) = schema.constraints.get(exclusive).cloned() {
            schema.constraints.remove(exclusive);
            if is_exclusive && let Some(value) = schema.constraints.remove(limit) {
                schema.constraints.insert(exclusive.into(), value);
            }
        }
    }
}

fn has_reference(value: &Value) -> bool {
    match value {
        Value::Object(object) => object
            .iter()
            .any(|(key, value)| REFERENCES.contains(&key.as_str()) || has_reference(value)),
        Value::Array(items) => items.iter().any(has_reference),
        _ => false,
    }
}

/// The schemas right below a schema: those of its values and the parts of its
/// combinators. The list that `items` can be is a rule of its own.
pub(super) fn nested_schemas(object: &Map<String, Value>) -> impl Iterator<Item = &Value> {
    let properties = object.get("properties").and_then(Value::as_object);
    let parts = COMBINATORS
        .iter()
        .filter_map(|keyword| object.get(*keyword).and_then(Value::as_array));
    let others = ["items", "additionalProperties"]
        .iter()
        .filter_map(|keyword| object.get(*keyword))
        .filter(|value| !value.is_array());
    properties
        .into_iter()
        .flat_map(Map::values)
        .chain(parts.flatten())
        .chain(others)
}

/// Whether `object` has a rule for what is in a value, which is not read past
/// the depth bound. `true` and `{}` allow everything.
pub(super) fn has_nested_rule(object: &Map<String, Value>) -> bool {
    let has_members = |value: &Value| value.as_object().is_some_and(|members| !members.is_empty());
    object.get("properties").is_some_and(has_members)
        || nested_schemas(object).any(|schema| has_members(schema) || schema == false)
        || !required_names(object).is_empty()
}

/// The `required` list of a schema object.
pub(super) fn required_names(object: &Map<String, Value>) -> Vec<String> {
    object
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(sanitize_text)
        .collect()
}

/// `type`: one name, or the names of a 3.1 type array.
pub(super) fn type_names(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(name)) => vec![sanitize_text(name)],
        Some(Value::Array(names)) => names
            .iter()
            .filter_map(Value::as_str)
            .map(sanitize_text)
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn value_type(value: &Value) -> String {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
    .into()
}

/// The one type the keywords of a schema are for.
pub(super) fn implied_type(has: impl Fn(&str) -> bool) -> Option<String> {
    if has("items") {
        Some("array".into())
    } else if has("properties") || has("additionalProperties") || has("required") {
        Some("object".into())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rules(object: Value) -> Schema {
        let mut schema = Schema::default();
        read_rules(&mut schema, object.as_object().unwrap());
        schema
    }

    #[test]
    fn the_flag_of_3_0_is_the_limit_of_3_1() {
        for (written, limits) in [
            (
                json!({"minimum": 1, "exclusiveMinimum": true, "maximum": 9, "exclusiveMaximum": true}),
                json!({"exclusiveMinimum": 1, "exclusiveMaximum": 9}),
            ),
            (
                json!({"minimum": 1, "exclusiveMinimum": false}),
                json!({"minimum": 1}),
            ),
            (
                json!({"exclusiveMinimum": 1, "minimum": 0}),
                json!({"exclusiveMinimum": 1, "minimum": 0}),
            ),
        ] {
            assert_eq!(Value::Object(rules(written).constraints), limits);
        }
    }

    #[test]
    fn a_rule_that_points_into_the_document_is_named() {
        let schema =
            rules(json!({"not": {"allOf": [{"$ref": "#/a"}]}, "contains": {"type": "string"}}));
        assert_eq!(
            Value::Object(schema.constraints),
            json!({"contains": {"type": "string"}})
        );
        assert_eq!(
            schema.limitations,
            [SchemaLimitation::KeywordNotRead {
                keyword: "not".into()
            }]
        );
    }
}
