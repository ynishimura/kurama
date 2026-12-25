//! `oneOf` / `anyOf` as one schema: an enum where the alternatives are nothing
//! but values, otherwise the first of them, with the types that the others
//! take. The types are read without the schemas.

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::Value;

use super::openapi_schema::{Document, add_names, allow_null};
use super::schema_keywords::{implied_type, nested_schemas, type_names, value_type};
use crate::domain::types::api_spec::{ANY_TYPE, Schema, SchemaLimitation};

pub(super) const COMBINATORS: [&str; 3] = ["allOf", "oneOf", "anyOf"];

/// How deep combinators are followed for their types, for the call stack: the
/// work is bounded by [`ReferenceTypes`].
const MAX_COMBINATOR_DEPTH: usize = 64;

/// What is the same at every place that refers to a list of alternatives.
pub(super) struct Alternatives {
    /// The types of each of them.
    types: Vec<Vec<String>>,
    /// Their enum, where all are nothing but values.
    values: Option<Schema>,
}

/// The types behind each reference followed so far. One still being followed
/// has none, so a way back to it ends there and adds nothing.
type ReferenceTypes<'d> = HashMap<&'d str, Vec<String>>;

impl<'d> Document<'d> {
    /// The `parts` of `keyword` as one schema, and a limitation where that is
    /// not all of them. `X` or `null` is no choice: it is `X` with `null`
    /// beside its types.
    pub(super) fn alternatives(
        &mut self,
        keyword: &'static str,
        parts: &'d [Value],
        depth: usize,
        stack: &mut Vec<String>,
    ) -> Schema {
        let known = self.known_alternatives(parts);
        let (nulls, others): (Vec<_>, Vec<_>) = parts
            .iter()
            .zip(&known.types)
            .partition(|(_, types)| *types == &["null"]);
        let Some(((first, _), left_out)) = others.split_first() else {
            return self.schema(&parts[0], depth, stack);
        };
        let listed = known.values.clone().filter(|_| !left_out.is_empty());
        let is_whole = left_out.is_empty() || listed.is_some();
        let mut schema = listed.unwrap_or_else(|| self.schema(first, depth, stack));
        if is_whole && (nulls.is_empty() || schema.unresolved_ref.is_none()) {
            if !nulls.is_empty() {
                allow_null(&mut schema);
            }
            return schema;
        }
        let mut types = Vec::new();
        for (_, more) in left_out.iter().chain(&nulls) {
            add_names(&mut types, more);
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

    fn known_alternatives(&mut self, parts: &'d [Value]) -> Rc<Alternatives> {
        if let Some(known) = self.alternatives.get(&parts.as_ptr()) {
            return Rc::clone(known);
        }
        let mut references = ReferenceTypes::new();
        let types: Vec<_> = parts
            .iter()
            .map(|part| self.taken_types(part, 0, &mut references))
            .collect();
        // Only the enum is part of a schema, not what is read for it.
        let nodes = self.nodes;
        let values = self.listed_values(parts, &types);
        self.nodes = nodes;
        let known = Rc::new(Alternatives { types, values });
        self.alternatives.insert(parts.as_ptr(), Rc::clone(&known));
        known
    }

    /// The enum of all the values of `parts` but `null`, with their `types`;
    /// `None` where one has another rule. One with a schema below it is left
    /// out too: how much of that is read depends on the place.
    fn listed_values(&mut self, parts: &'d [Value], types: &[Vec<String>]) -> Option<Schema> {
        let mut listed = Schema::default();
        let mut all_types = Vec::new();
        for (part, types) in parts.iter().zip(types).filter(|(_, t)| *t != &["null"]) {
            let object = self.deref(part)?.as_object()?;
            object.get("enum").or(object.get("const"))?;
            if nested_schemas(object).next().is_some() {
                return None;
            }
            self.nodes = 0;
            let mut schema = self.schema(part, 0, &mut Vec::new());
            for value in std::mem::take(&mut schema.enum_values) {
                if !listed.enum_values.contains(&value) {
                    listed.enum_values.push(value);
                }
            }
            schema.set_types(Vec::new());
            (schema.default, schema.example) = (None, None);
            if schema != Schema::default() {
                return None;
            }
            add_names(&mut all_types, types);
        }
        listed.set_types(all_types);
        Some(listed)
    }

    /// The types of the values a schema takes: its own, or those of its
    /// combinators, or the one its keywords are for.
    fn taken_types(
        &mut self,
        value: &'d Value,
        depth: usize,
        known: &mut ReferenceTypes<'d>,
    ) -> Vec<String> {
        let reference = value.get("$ref").and_then(Value::as_str);
        if let Some(reference) = reference {
            if let Some(types) = known.get(reference) {
                return types.clone();
            }
            known.insert(reference, Vec::new());
        }
        let mut types = self.read_types(value, depth, known);
        if types.is_empty() {
            types.push(ANY_TYPE.into());
        }
        if let Some(reference) = reference {
            known.insert(reference, types.clone());
        }
        types
    }

    fn read_types(
        &mut self,
        value: &'d Value,
        depth: usize,
        known: &mut ReferenceTypes<'d>,
    ) -> Vec<String> {
        let Some(object) = self.deref(value).and_then(Value::as_object) else {
            return Vec::new();
        };
        let mut types = type_names(object.get("type"));
        for keyword in COMBINATORS {
            if !types.is_empty() || depth >= MAX_COMBINATOR_DEPTH {
                break;
            }
            let parts = object.get(keyword).and_then(Value::as_array);
            for part in parts.into_iter().flatten() {
                add_names(&mut types, &self.taken_types(part, depth + 1, known));
            }
            // Every part of `allOf` holds: one that names a type is enough.
            if keyword == "allOf" {
                types.retain(|name| name != ANY_TYPE);
            }
        }
        if types.is_empty() {
            let values = object.get("enum").and_then(Value::as_array);
            let values = values.into_iter().flatten().chain(object.get("const"));
            add_names(&mut types, &values.map(value_type).collect::<Vec<_>>());
        }
        if types.is_empty() {
            types.extend(implied_type(|keyword| object.contains_key(keyword)));
        }
        if object.get("nullable") == Some(&Value::Bool(true)) && !types.is_empty() {
            add_names(&mut types, &["null".into()]);
        }
        types
    }
}
