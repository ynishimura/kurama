//! The reduced `Schema` of a JSON Schema object inside an OpenAPI document:
//! local `$ref`s and their chains followed to a bounded depth, a level less
//! where that makes too many schemas, a cycle ended in a bare object, `allOf`
//! merged (`schema_merge`) and `oneOf` / `anyOf` made one schema
//! (`schema_alternatives`). Every reference that does not resolve leaves one
//! warning line, and every other reduction a `SchemaLimitation` on the schema
//! it reduced.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use serde_json::{Map, Value};

use super::openapi::{MAX_SCHEMA_DEPTH, sanitize_text, sanitize_value};
use super::schema_alternatives::Alternatives;
use super::schema_keywords::{
    has_nested_rule, implied_type, nested_schemas, read_rules, required_names, type_names,
};
use super::schema_merge::merge_schemas;
use crate::domain::types::api_spec::{Property, Schema, SchemaLimitation};
use crate::domain::types::limits::SHAPE;

/// The document references resolve in, and the warnings reading it left.
pub(super) struct Document<'d> {
    value: &'d Value,
    pub(super) warnings: Vec<String>,
    /// The alternatives at an address of the document, which is read at every
    /// place that refers to it.
    pub(super) alternatives: HashMap<*const Value, Rc<Alternatives>>,
    /// The schemas whose references were looked at for the warnings.
    reported: HashSet<*const Map<String, Value>>,
    /// The level at which nothing nested is read, for the schema being read.
    depth_bound: usize,
    /// The schemas it is made of so far.
    pub(super) nodes: usize,
    /// How many references were followed: the work of a test.
    #[cfg(test)]
    pub(super) lookups: std::cell::Cell<usize>,
}

impl<'d> Document<'d> {
    pub(super) fn new(value: &'d Value) -> Self {
        Self {
            value,
            warnings: Vec::new(),
            alternatives: HashMap::new(),
            reported: HashSet::new(),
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
        self.report_unresolved(value.as_object());
        self.read_within_bounds(|document| document.schema(value, 0, &mut Vec::new()))
    }

    /// The same of an object that is a schema and more: a Swagger 2.0
    /// parameter keeps its type and rules beside its name and place.
    pub(super) fn root_fields(&mut self, object: &'d Map<String, Value>) -> Schema {
        self.report_unresolved(Some(object));
        let mut schema =
            self.read_within_bounds(|document| document.schema_fields(object, 0, &mut Vec::new()));
        for field in PARAMETER_FIELDS {
            schema.constraints.remove(field);
        }
        schema
    }

    /// Warn of each reference below a schema that does not resolve. This walk
    /// comes to every schema of the document once, so the warnings do not
    /// depend on how much of a large one is read.
    fn report_unresolved(&mut self, root: Option<&'d Map<String, Value>>) {
        let mut found = VecDeque::from_iter(root);
        while let Some(object) = found.pop_front() {
            if !self.reported.insert(object) {
                continue;
            }
            found.extend(nested_schemas(object).filter_map(Value::as_object));
            if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
                match self.lookup(reference) {
                    Some(target) => found.extend(target.as_object()),
                    None => self.warn(format!("$ref {reference} is not resolved")),
                }
            }
        }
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
        // Past the bound nothing nested is read, a combinator's parts
        // included: each part may be a `$ref` that adds no object level.
        if depth < self.depth_bound {
            schema = self.add_nested_rules(schema, object, depth, stack);
        } else if has_nested_rule(object) {
            schema.limitations.push(SchemaLimitation::DepthBound);
        }
        if is_nullable_without_type(object) {
            allow_null(&mut schema);
        }
        schema
    }

    /// `schema` with the rules of `object` for what is in a value, and those
    /// of its combinators.
    fn add_nested_rules(
        &mut self,
        mut schema: Schema,
        object: &'d Map<String, Value>,
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Schema {
        let parts = |keyword: &str| -> &'d [Value] {
            object
                .get(keyword)
                .and_then(Value::as_array)
                .map_or(&[], Vec::as_slice)
        };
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
#[path = "openapi_schema_tests.rs"]
mod tests;
