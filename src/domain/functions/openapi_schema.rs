//! The reduced `Schema` of a JSON Schema object inside an OpenAPI document:
//! local `$ref`s and their chains followed to a bounded depth, a cycle
//! ended in a bare object, `allOf` merged (`schema_merge`) and the first
//! `oneOf` / `anyOf` alternative kept. Every reference that does not resolve
//! leaves one warning line, and every other reduction a `SchemaLimitation` on
//! the schema it reduced.

use serde_json::{Map, Value};

use super::openapi::{MAX_SCHEMA_DEPTH, sanitize_text, sanitize_value};
use super::schema_keywords::{implied_type, read_rules, required_names, type_names, value_type};
use super::schema_merge::merge_schemas;
use crate::domain::types::api_spec::{ANY_TYPE, Property, Schema, SchemaLimitation};

/// The document references resolve in, and the warnings reading it left.
pub(super) struct Document<'d> {
    value: &'d Value,
    pub(super) warnings: Vec<String>,
}

impl<'d> Document<'d> {
    pub(super) fn new(value: &'d Value) -> Self {
        Self {
            value,
            warnings: Vec::new(),
        }
    }

    pub(super) fn value(&self) -> &'d Value {
        self.value
    }

    pub(super) fn warn(&mut self, line: String) {
        let line = sanitize_text(&line);
        if !self.warnings.contains(&line) {
            self.warnings.push(line);
        }
    }

    /// The value a local `#/...` reference points at.
    fn lookup(&self, reference: &str) -> Option<&'d Value> {
        let pointer = reference.strip_prefix('#')?;
        self.value.pointer(pointer)
    }

    /// `value` with a `$ref` followed; `None` for a reference that does
    /// not resolve (a warning is recorded).
    pub(super) fn deref(&mut self, value: &'d Value) -> Option<&'d Value> {
        let mut current = value;
        for _ in 0..MAX_SCHEMA_DEPTH {
            let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
                return Some(current);
            };
            match self.lookup(reference) {
                Some(target) => current = target,
                None => {
                    self.warn(format!("$ref {reference} is not resolved"));
                    return None;
                }
            }
        }
        Some(current)
    }

    /// The reduced schema of a schema object at the top of an operation.
    pub(super) fn root_schema(&mut self, value: &'d Value) -> Schema {
        let mut schema = self.schema(value, 0, &mut Vec::new());
        name_implied_types(&mut schema);
        schema
    }

    /// The same of an object that is a schema and more: a Swagger 2.0
    /// parameter keeps its type and rules beside its name and place.
    pub(super) fn root_fields(&mut self, object: &'d Map<String, Value>) -> Schema {
        let mut schema = self.schema_fields(object, 0, &mut Vec::new());
        for field in PARAMETER_FIELDS {
            schema.constraints.remove(field);
        }
        name_implied_types(&mut schema);
        schema
    }

    /// The reduced schema of `value`, `$ref`s followed; `stack` holds the
    /// references being followed, so a cycle ends in a bare object. A chain
    /// of references is followed in a loop and counts toward the depth
    /// bound on its own, so a long acyclic chain that adds no object level
    /// ends in a limitation instead of recursing without a bound.
    fn schema(&mut self, value: &'d Value, depth: usize, stack: &mut Vec<String>) -> Schema {
        let outer = stack.len();
        let mut current = value;
        let mut beside = Vec::new();
        let mut schema = loop {
            let object = match current {
                Value::Object(object) => object,
                Value::Bool(false) => break Schema::never(),
                _ => break Schema::default(),
            };
            let Some(reference) = object.get("$ref").and_then(Value::as_str) else {
                break self.schema_fields(object, depth, stack);
            };
            beside.push(object);
            if stack.iter().any(|seen| seen == reference) {
                break Schema {
                    type_name: "object".into(),
                    limitations: vec![SchemaLimitation::Cycle {
                        reference: sanitize_text(reference),
                    }],
                    ..Schema::default()
                };
            }
            if stack.len() - outer >= MAX_SCHEMA_DEPTH {
                break Schema {
                    limitations: vec![SchemaLimitation::DepthBound],
                    ..Schema::default()
                };
            }
            match self.lookup(reference) {
                Some(target) => {
                    stack.push(reference.to_string());
                    current = target;
                }
                None => {
                    self.warn(format!("$ref {reference} is not resolved"));
                    break Schema {
                        unresolved_ref: Some(sanitize_text(reference)),
                        ..Schema::default()
                    };
                }
            }
        };
        // What stands beside a `$ref` holds together with what it points at.
        for object in beside.into_iter().rev().filter(|object| object.len() > 1) {
            schema = merge_schemas(self.schema_fields(object, depth, stack), schema);
            if is_nullable_without_type(object) {
                allow_null(&mut schema);
            }
        }
        stack.truncate(outer);
        schema
    }

    fn schema_fields(
        &mut self,
        object: &'d Map<String, Value>,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Schema {
        let mut schema = Schema::default();
        let mut types = type_names(object.get("type"));
        // 3.0 says with `nullable` what 3.1 says with a `null` entry.
        if object.get("nullable") == Some(&Value::Bool(true))
            && !types.is_empty()
            && !types.iter().any(|name| name == "null")
        {
            types.push("null".into());
        }
        schema.set_types(types);
        if let Some(values) = object.get("enum").and_then(Value::as_array) {
            schema.enum_values = values.iter().map(sanitize_value).collect();
        }
        read_rules(&mut schema, object);
        schema.default = object.get("default").map(sanitize_value);
        schema.example = object
            .get("example")
            .or_else(|| object.get("examples")?.as_array()?.first())
            .map(sanitize_value);
        if let Some(value) = object.get("const") {
            let fixed = Schema {
                enum_values: vec![sanitize_value(value)],
                ..Schema::default()
            };
            schema = merge_schemas(schema, fixed);
        }
        let parts = |keyword: &str| -> &'d [Value] {
            object
                .get(keyword)
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice)
        };
        // Past the bound nothing nested is read, a combinator's parts
        // included: each part may be a `$ref` that adds no object level.
        if depth >= MAX_SCHEMA_DEPTH {
            let is_nested = ["items", "additionalProperties", "properties"]
                .iter()
                .filter_map(|keyword| object.get(*keyword))
                .any(|value| value.is_object() || value == &Value::Bool(false));
            if is_nested || COMBINATORS.iter().any(|keyword| !parts(keyword).is_empty()) {
                schema.limitations.push(SchemaLimitation::DepthBound);
            }
            return schema;
        }
        let mut nested = |keyword: &str| {
            let value = object.get(keyword).filter(|value| !value.is_array())?;
            Some(Box::new(self.schema(value, depth + 1, stack)))
        };
        schema.items = nested("items");
        schema.additional_properties = nested("additionalProperties");
        for (name, value) in object
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            schema.properties.push(Property {
                name: sanitize_text(name),
                required: false,
                schema: self.schema(value, depth + 1, stack),
            });
        }
        for name in required_names(object) {
            match schema.properties.iter_mut().find(|p| p.name == name) {
                Some(property) => property.required = true,
                // Without a property of its own its value is an additional one.
                None => schema.properties.push(Property {
                    name,
                    required: true,
                    schema: schema
                        .additional_properties
                        .as_deref()
                        .filter(|rest| !rest.is_never())
                        .cloned()
                        .unwrap_or_default(),
                }),
            }
        }
        for part in parts("allOf") {
            schema = merge_schemas(schema, self.schema(part, depth + 1, stack));
        }
        for keyword in ["oneOf", "anyOf"] {
            if !parts(keyword).is_empty() {
                let kept = self.first_alternative(keyword, parts(keyword), depth, stack);
                schema = merge_schemas(schema, kept);
            }
        }
        if is_nullable_without_type(object) {
            allow_null(&mut schema);
        }
        schema
    }

    /// The first of `parts` that takes more than `null`, and a limitation
    /// where that is not all of them. `X` or `null` is no choice: it is `X`
    /// with `null` beside its types.
    fn first_alternative(
        &mut self,
        keyword: &'static str,
        parts: &'d [Value],
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Schema {
        let (nulls, others): (Vec<&Value>, Vec<&Value>) = parts
            .iter()
            .partition(|part| self.taken_types(part, 0) == ["null"]);
        let Some((first, left_out)) = others.split_first() else {
            return self.schema(&parts[0], depth + 1, stack);
        };
        let mut schema = self.schema(first, depth + 1, stack);
        if left_out.is_empty() && (nulls.is_empty() || schema.unresolved_ref.is_none()) {
            if !nulls.is_empty() {
                allow_null(&mut schema);
            }
            return schema;
        }
        let mut types = Vec::new();
        for part in left_out.iter().chain(&nulls) {
            add_names(&mut types, self.taken_types(part, 0));
        }
        schema
            .limitations
            .push(SchemaLimitation::FirstAlternativeOnly {
                keyword,
                alternatives: parts.len(),
                types,
            });
        schema
    }

    /// The types of the values a schema takes, read without the schema: its
    /// own, or those of its combinators, or the one its keywords are for.
    fn taken_types(&mut self, value: &'d Value, depth: usize) -> Vec<String> {
        let any = || vec![ANY_TYPE.to_string()];
        let Some(object) = self.deref(value).and_then(Value::as_object) else {
            return any();
        };
        let mut types = type_names(object.get("type"));
        for keyword in COMBINATORS {
            let parts = object.get(keyword).and_then(Value::as_array);
            if !types.is_empty() || depth >= MAX_SCHEMA_DEPTH {
                break;
            }
            for part in parts.into_iter().flatten() {
                add_names(&mut types, self.taken_types(part, depth + 1));
            }
            // Every part of `allOf` holds: one that names a type is enough.
            if keyword == "allOf" {
                types.retain(|name| name != ANY_TYPE);
            }
        }
        if types.is_empty() {
            let values = object.get("enum").and_then(Value::as_array);
            let values = values.into_iter().flatten().chain(object.get("const"));
            add_names(&mut types, values.map(value_type).collect());
        }
        if types.is_empty() {
            types.extend(implied_type(|keyword| object.contains_key(keyword)));
        }
        if object.get("nullable") == Some(&Value::Bool(true)) {
            add_names(&mut types, vec!["null".into()]);
        }
        if types.is_empty() { any() } else { types }
    }
}

const COMBINATORS: [&str; 3] = ["allOf", "oneOf", "anyOf"];

/// The fields of a parameter that say nothing of its value.
const PARAMETER_FIELDS: [&str; 7] = [
    "name",
    "in",
    "style",
    "explode",
    "allowReserved",
    "allowEmptyValue",
    "collectionFormat",
];

fn add_names(names: &mut Vec<String>, more: Vec<String>) {
    for name in more {
        if !names.contains(&name) {
            names.push(name);
        }
    }
}

/// `nullable` beside a `$ref` or a combinator, which have the type.
fn is_nullable_without_type(object: &Map<String, Value>) -> bool {
    object.get("nullable") == Some(&Value::Bool(true)) && !object.contains_key("type")
}

/// Put `null` beside the values `schema` takes.
fn allow_null(schema: &mut Schema) {
    imply_type(schema);
    let mut types = schema.own_types();
    if !types.is_empty() {
        add_names(&mut types, vec!["null".into()]);
        schema.set_types(types);
    }
    if !schema.enum_values.is_empty() && !schema.enum_values.contains(&Value::Null) {
        schema.enum_values.push(Value::Null);
    }
}

fn imply_type(schema: &mut Schema) {
    if schema.type_name.is_empty()
        && let Some(name) = implied_type(|keyword| match keyword {
            "items" => schema.items.is_some(),
            "additionalProperties" => schema.additional_properties.is_some(),
            _ => !schema.properties.is_empty(),
        })
    {
        schema.type_name = name;
    }
}

/// Name the type of every schema that leaves it to its keywords. It is no
/// rule of the document, so it waits until all parts are merged.
fn name_implied_types(schema: &mut Schema) {
    imply_type(schema);
    let nested = [&mut schema.items, &mut schema.additional_properties];
    for schema in nested.into_iter().flatten() {
        name_implied_types(schema);
    }
    for property in &mut schema.properties {
        name_implied_types(&mut property.schema);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `wrap` applied `levels` times around an object with one property.
    fn nested(levels: usize, wrap: impl Fn(Value) -> Value) -> Value {
        (0..levels).fold(
            json!({"type": "object", "properties": {"deep": {"type": "string"}}}),
            |inner, _| wrap(inner),
        )
    }

    fn reduced(value: &Value) -> Schema {
        let document = json!({});
        Document::new(&document).root_schema(value)
    }

    fn innermost(mut schema: &Schema) -> &Schema {
        while let Some(items) = &schema.items {
            schema = items;
        }
        schema
    }

    /// A document whose `components/schemas/s0` is a chain of `hops`
    /// references ending in an object with one property.
    fn ref_chain(hops: usize) -> Value {
        let mut schemas = Map::new();
        for hop in 0..hops {
            schemas.insert(
                format!("s{hop}"),
                json!({"$ref": format!("#/components/schemas/s{}", hop + 1)}),
            );
        }
        schemas.insert(
            format!("s{hops}"),
            json!({"type": "object", "properties": {"deep": {"type": "string"}}}),
        );
        json!({"components": {"schemas": schemas}})
    }

    fn reduced_chain(hops: usize) -> Schema {
        let document = ref_chain(hops);
        let start = json!({"$ref": "#/components/schemas/s0"});
        Document::new(&document).root_schema(&start)
    }

    #[test]
    fn a_reference_chain_up_to_the_depth_bound_is_followed_to_its_end() {
        // `start` itself is the first hop.
        let schema = reduced_chain(MAX_SCHEMA_DEPTH - 1);
        assert_eq!(schema.type_name, "object");
        assert_eq!(schema.properties[0].name, "deep");
        assert!(schema.limitations.is_empty(), "{schema:?}");
    }

    #[test]
    fn a_reference_chain_past_the_depth_bound_ends_as_a_limitation() {
        let schema = reduced_chain(MAX_SCHEMA_DEPTH);
        assert!(schema.properties.is_empty(), "{schema:?}");
        assert_eq!(schema.limitations, [SchemaLimitation::DepthBound]);
    }

    #[test]
    fn a_very_long_reference_chain_does_not_exhaust_the_stack() {
        let schema = reduced_chain(200_000);
        assert_eq!(schema.limitations, [SchemaLimitation::DepthBound]);
    }

    #[test]
    fn a_very_long_chain_through_combinators_does_not_exhaust_the_stack() {
        for keyword in ["allOf", "oneOf", "anyOf"] {
            let mut schemas = Map::new();
            for hop in 0..200_000 {
                schemas.insert(
                    format!("s{hop}"),
                    json!({keyword: [{"$ref": format!("#/components/schemas/s{}", hop + 1)}]}),
                );
            }
            let document = json!({"components": {"schemas": schemas}});
            let start = json!({"$ref": "#/components/schemas/s0"});
            let schema = Document::new(&document).root_schema(&start);
            assert_eq!(
                schema.limitations,
                [SchemaLimitation::DepthBound],
                "{keyword}"
            );
        }
    }

    #[test]
    fn a_cycle_inside_a_reference_chain_is_still_a_cycle() {
        let document = json!({"components": {"schemas": {
            "a": {"$ref": "#/components/schemas/b"},
            "b": {"$ref": "#/components/schemas/a"},
        }}});
        let start = json!({"$ref": "#/components/schemas/a"});
        let schema = Document::new(&document).root_schema(&start);
        assert_eq!(
            schema.limitations,
            [SchemaLimitation::Cycle {
                reference: "#/components/schemas/a".into()
            }]
        );
    }

    #[test]
    fn schema_reading_stops_at_the_depth_bound_through_every_kind_of_nesting() {
        let past_the_bound = MAX_SCHEMA_DEPTH + 2;
        for wrap in [
            |inner| json!({"allOf": [inner]}),
            |inner| json!({"oneOf": [inner]}),
            |inner| json!({"anyOf": [inner]}),
        ] {
            let schema = reduced(&nested(past_the_bound, wrap));
            assert!(schema.properties.is_empty(), "{schema:?}");
            assert!(!reduced(&nested(1, wrap)).properties.is_empty());
        }
        let schema = reduced(&nested(
            past_the_bound,
            |inner| json!({"type": "array", "items": inner}),
        ));
        let deepest = innermost(&schema);
        assert!(deepest.properties.is_empty(), "{schema:?}");
        assert_eq!(deepest.type_name, "array");
    }

    /// `{"required": [...]}` alone tightens the other parts of an `allOf`, in
    /// any order, and a part that names a property again says no less of it.
    #[test]
    fn the_parts_of_an_all_of_add_up() {
        let base = json!({"type": "object", "properties": {
            "id": {"type": "integer"}, "name": {"type": "string"}
        }});
        let tightened = json!({"required": ["id"], "properties": {"id": {}}});
        for parts in [
            json!([base, tightened]),
            json!([tightened, base]),
            json!([base, {"required": ["id"]}]),
            json!([{"required": ["id"]}, base]),
        ] {
            let schema = reduced(&json!({"allOf": parts}));
            let properties: Vec<_> = schema
                .properties
                .iter()
                .map(|p| (p.name.as_str(), p.schema.type_name.as_str(), p.required))
                .collect();
            assert_eq!(
                properties,
                [("id", "integer", true), ("name", "string", false)],
                "{parts}"
            );
        }
        let schema = reduced(&json!({
            "allOf": [{"type": "string", "maxLength": 9, "pattern": "^a"}, {"maxLength": 5}],
            "minLength": 1
        }));
        assert_eq!(
            Value::Object(schema.constraints),
            json!({"maxLength": 5, "pattern": "^a", "minLength": 1})
        );
    }
}
