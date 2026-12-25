//! The reduced `Schema` of a JSON Schema object inside an OpenAPI document:
//! local `$ref`s and their chains followed to a bounded depth, a level less
//! where that makes too many schemas, a cycle ended in a bare object, `allOf`
//! merged (`schema_merge`) and `oneOf` / `anyOf` made one schema
//! (`schema_alternatives`). Every reference that does not resolve leaves one
//! warning line, and every other reduction a `SchemaLimitation` on the schema
//! it reduced.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::openapi::{MAX_SCHEMA_DEPTH, sanitize_text, sanitize_value};
use super::schema_alternatives::COMBINATORS;
use super::schema_keywords::{implied_type, read_rules, required_names, type_names};
use super::schema_merge::merge_schemas;
use crate::domain::types::api_spec::{Property, Schema, SchemaLimitation};
use crate::domain::types::limits::SHAPE;

/// The document references resolve in, and the warnings reading it left.
pub(super) struct Document<'d> {
    value: &'d Value,
    pub(super) warnings: Vec<String>,
    /// The types of the alternatives at an address of the document, which is
    /// read at every place that refers to it.
    pub(super) alternative_types: HashMap<*const Value, Vec<Vec<String>>>,
    /// The level at which nothing nested is read, for the schema being read.
    depth_bound: usize,
    /// The schemas it is made of so far.
    nodes: usize,
    /// How many references were followed: the work of a test.
    #[cfg(test)]
    pub(super) lookups: std::cell::Cell<usize>,
}

impl<'d> Document<'d> {
    pub(super) fn new(value: &'d Value) -> Self {
        Self {
            value,
            warnings: Vec::new(),
            alternative_types: HashMap::new(),
            depth_bound: MAX_SCHEMA_DEPTH,
            nodes: 0,
            #[cfg(test)]
            lookups: Default::default(),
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
        #[cfg(test)]
        self.lookups.set(self.lookups.get() + 1);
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
        self.read_within_bounds(|document| document.schema(value, 0, &mut Vec::new()))
    }

    /// The same of an object that is a schema and more: a Swagger 2.0
    /// parameter keeps its type and rules beside its name and place.
    pub(super) fn root_fields(&mut self, object: &'d Map<String, Value>) -> Schema {
        let mut schema =
            self.read_within_bounds(|document| document.schema_fields(object, 0, &mut Vec::new()));
        for field in PARAMETER_FIELDS {
            schema.constraints.remove(field);
        }
        schema
    }

    /// What `read` makes of a schema at the depth bound, or at the first level
    /// above it with no more than `SHAPE.nodes`. So a large one is cut at one
    /// level everywhere, whatever the order of its properties.
    fn read_within_bounds(&mut self, read: impl Fn(&mut Self) -> Schema) -> Schema {
        let mut schema = Schema::default();
        for depth_bound in (0..=MAX_SCHEMA_DEPTH).rev() {
            (self.depth_bound, self.nodes) = (depth_bound, 0);
            schema = read(self);
            if self.nodes <= SHAPE.nodes {
                break;
            }
        }
        name_implied_types(&mut schema);
        schema
    }

    /// The reduced schema of `value`, `$ref`s followed; `stack` holds the
    /// references being followed, so a cycle ends in a bare object. A chain
    /// of references is followed in a loop and counts toward the depth
    /// bound on its own, so a long acyclic chain that adds no object level
    /// ends in a limitation instead of recursing without a bound. Over the
    /// bound of nodes nothing more is read: what there is will be dropped.
    pub(super) fn schema(
        &mut self,
        value: &'d Value,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Schema {
        self.nodes += 1;
        if self.nodes > SHAPE.nodes {
            return Schema::default();
        }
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
            schema = merge_schemas(
                self.schema_fields(object, depth, stack),
                schema,
                &mut self.nodes,
            );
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
            schema = merge_schemas(schema, fixed, &mut self.nodes);
        }
        let parts = |keyword: &str| -> &'d [Value] {
            object
                .get(keyword)
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice)
        };
        // Past the bound nothing nested is read, a combinator's parts
        // included: each part may be a `$ref` that adds no object level.
        if depth >= self.depth_bound {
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
        let mut unlisted = Schema::default();
        for name in required_names(object) {
            match schema.properties.iter_mut().find(|p| p.name == name) {
                Some(property) => property.required = true,
                None => unlisted.properties.push(Property {
                    name,
                    required: true,
                    schema: Schema::default(),
                }),
            }
        }
        // Without a property of its own its value is an additional one.
        schema = merge_schemas(schema, unlisted, &mut self.nodes);
        for part in parts("allOf") {
            let part = self.schema(part, depth + 1, stack);
            schema = merge_schemas(schema, part, &mut self.nodes);
        }
        for keyword in ["oneOf", "anyOf"] {
            if !parts(keyword).is_empty() {
                let part = self.alternatives(keyword, parts(keyword), depth + 1, stack);
                schema = merge_schemas(schema, part, &mut self.nodes);
            }
        }
        if is_nullable_without_type(object) {
            allow_null(&mut schema);
        }
        schema
    }
}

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

pub(super) fn add_names(names: &mut Vec<String>, more: &[String]) {
    for name in more {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
}

/// `nullable` beside a `$ref` or a combinator, which have the type.
fn is_nullable_without_type(object: &Map<String, Value>) -> bool {
    object.get("nullable") == Some(&Value::Bool(true)) && !object.contains_key("type")
}

/// Put `null` beside the values `schema` takes.
pub(super) fn allow_null(schema: &mut Schema) {
    imply_type(schema);
    let mut types = schema.own_types();
    if !types.is_empty() {
        add_names(&mut types, &["null".into()]);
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
    use super::super::schema_merge::count_nodes;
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

    /// 30 schemas in six layers of five, each with a reference to all five of
    /// the next layer: 19531 schemas to the depth bound.
    fn referring() -> Value {
        let schemas: Map<String, Value> = (0..30)
            .map(|n| {
                let next = (n / 5 + 1) % 6 * 5;
                let properties: Map<String, Value> = (next..next + 5)
                    .map(|to| {
                        let reference = format!("#/components/schemas/s{to}");
                        (format!("p{to}"), json!({ "$ref": reference }))
                    })
                    .collect();
                (format!("s{n}"), json!({ "properties": properties }))
            })
            .collect();
        json!({"components": {"schemas": schemas}})
    }

    #[test]
    fn a_schema_over_the_node_bound_is_read_with_one_level_less() {
        let value = referring();
        let start = json!({"$ref": "#/components/schemas/s0"});
        let schema = Document::new(&value).root_schema(&start);
        assert_eq!(count_nodes(&schema), 1 + 5 + 25 + 125 + 625 + 3125);
        assert!(count_nodes(&schema) <= SHAPE.nodes);
        let mut level = vec![&schema];
        for _ in 0..MAX_SCHEMA_DEPTH - 1 {
            assert!(level.iter().all(|schema| schema.limitations.is_empty()));
            let properties = level.iter().flat_map(|schema| &schema.properties);
            level = properties.map(|property| &property.schema).collect();
        }
        assert!(
            level
                .iter()
                .all(|schema| schema.limitations == [SchemaLimitation::DepthBound]),
            "every schema of the last level is named as cut, and no other"
        );
    }

    /// The rule for the names a part does not list is copied to each of them.
    #[test]
    fn the_copies_a_merge_makes_count_toward_the_node_bound() {
        let mut value = referring();
        let names: Map<String, Value> = (0..100).map(|n| (format!("n{n}"), json!({}))).collect();
        value["start"] = json!({"allOf": [
            {"properties": names},
            {"additionalProperties": {"$ref": "#/components/schemas/s0"}}
        ]});
        let schema = Document::new(&value).root_schema(&value["start"]);
        assert_eq!(schema.properties.len(), 100);
        assert!(!schema.properties[99].schema.properties.is_empty());
        let nodes = count_nodes(&schema);
        assert!(nodes <= SHAPE.nodes, "{nodes} nodes");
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

    /// Subtypes that name their base, which lists them, and alternatives that
    /// refer to each other: the usual polymorphic forms.
    #[test]
    fn each_reference_is_followed_once_for_the_types_of_the_alternatives() {
        let count = 8;
        let reference = |name: String| json!({"$ref": format!("#/components/schemas/{name}")});
        let mut subtypes = Map::new();
        let listed: Vec<Value> = (0..count).map(|n| reference(format!("s{n}"))).collect();
        subtypes.insert("base".into(), json!({"oneOf": listed}));
        let mut mutual = Map::new();
        for n in 0..count {
            subtypes.insert(
                format!("s{n}"),
                json!({"allOf": [reference("base".into()), {"properties": {"a": {}}}]}),
            );
            let others: Vec<Value> = (0..count)
                .filter(|other| *other != n)
                .map(|other| reference(format!("s{other}")))
                .collect();
            mutual.insert(format!("s{n}"), json!({"oneOf": others}));
        }
        mutual.insert("base".into(), json!({"oneOf": listed}));
        for schemas in [subtypes, mutual] {
            let value = json!({"components": {"schemas": schemas}});
            let mut document = Document::new(&value);
            document.root_schema(&value["components"]["schemas"]["base"]);
            let levels = MAX_SCHEMA_DEPTH + 1;
            assert!(
                document.lookups.get() <= levels * (count + 2),
                "{} references followed",
                document.lookups.get()
            );
        }
    }

    /// Where every schema has properties too it is read at hundreds of places,
    /// and the types of its alternatives once for all of them.
    #[test]
    fn the_types_of_the_alternatives_are_known_the_next_time_a_schema_is_read() {
        let mut value = referring();
        let schemas = value["components"]["schemas"].as_object_mut().unwrap();
        let all: Vec<Value> = (0..30)
            .map(|n| json!({"$ref": format!("#/components/schemas/s{n}")}))
            .collect();
        for schema in schemas.values_mut() {
            schema["oneOf"] = json!(all);
        }
        let mut document = Document::new(&value);
        let start = &value["components"]["schemas"]["s0"];
        document.root_schema(start);
        document.lookups.set(0);
        assert!(count_nodes(&document.root_schema(start)) > 500);
        let levels = MAX_SCHEMA_DEPTH + 1;
        assert!(
            document.lookups.get() <= levels * SHAPE.nodes,
            "{} references followed",
            document.lookups.get()
        );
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
