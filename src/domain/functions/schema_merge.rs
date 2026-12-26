//! Schemas that all hold for one value, as one schema: the parts of an
//! `allOf`, what stands beside a combinator or a `$ref`, and a property that
//! several of them describe. Of a rule that two have the tighter one is kept;
//! where no one value says both, the rule is left out and a limitation names
//! it, so a value is limited the same way whichever comes first.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::domain::types::api_spec::{Property, Schema, SchemaLimitation};
use crate::domain::types::limits::SHAPE;

/// What all `parts` say together, whatever their order. `default` and
/// `example`, which limit nothing, are those of the first that has one. The
/// schemas that are copied are added to `nodes`.
pub(super) fn merge_schemas(mut parts: Vec<Schema>, nodes: &mut usize) -> Schema {
    if parts.iter().any(Schema::is_never) {
        return Schema::never();
    }
    parts.retain(|part| *part != Schema::default());
    if parts.len() < 2 {
        return parts.pop().unwrap_or_default();
    }
    let mut merged = Schema::default();
    let mut types: Vec<String> = Vec::new();
    let mut names = Names::default();
    let mut items: Vec<Schema> = Vec::new();
    let mut unresolved: Vec<SchemaLimitation> = Vec::new();
    // A rule that no value says for all parts is left out at the end, so that
    // the part after them does not bring half of it back.
    let mut unread: Vec<String> = Vec::new();
    for part in parts {
        let others = part.own_types();
        if types.is_empty() || others.is_empty() {
            types.extend(others);
        } else {
            types = shared_types(&types, &others);
            if types.is_empty() {
                unread.push("type".into());
            }
        }
        if merged.enum_values.is_empty() || part.enum_values.is_empty() {
            merged.enum_values.extend(part.enum_values);
        } else {
            let is_shared = |value: &Value| part.enum_values.contains(value);
            merged.enum_values.retain(is_shared);
            if merged.enum_values.is_empty() {
                unread.push("enum".into());
            }
        }
        for (keyword, value) in part.constraints {
            let tighter = match merged.constraints.get(&keyword) {
                Some(other) => tighter_value(&keyword, other, &value),
                None => Some(value),
            };
            match tighter {
                Some(value) => {
                    merged.constraints.insert(keyword, value);
                }
                None => unread.push(keyword),
            }
        }
        names.add_part(part.properties, part.additional_properties);
        items.extend(part.items.map(|items| *items));
        merged.default = merged.default.or(part.default);
        merged.example = merged.example.or(part.example);
        merged.limitations.extend(part.limitations);
        let limitation = |reference| SchemaLimitation::UnresolvedPart { reference };
        unresolved.extend(part.unresolved_ref.map(limitation));
    }
    if names.hold_rests(nodes) {
        unread.push("additionalProperties".into());
    }
    merged.items = merge_nested(items, nodes);
    merged.additional_properties = merge_nested(
        names.rests.into_iter().map(|(_, rest)| rest).collect(),
        nodes,
    );
    for (mut property, schemas) in names.properties {
        property.schema = merge_schemas(schemas, nodes);
        merged.properties.push(property);
    }
    let unread = unread.into_iter();
    let unread = unread.map(|keyword| SchemaLimitation::KeywordNotRead { keyword });
    let mut limitations = std::mem::take(&mut merged.limitations);
    limitations.extend(unresolved.into_iter().chain(unread));
    for limitation in limitations {
        if !merged.limitations.contains(&limitation) {
            merged.limitations.push(limitation);
        }
    }
    merged.set_types(types);
    leave_out_unread(&mut merged);
    merged
}

/// The names that the parts list, and what each part says of the others.
#[derive(Default)]
struct Names {
    /// Each name once, with the schemas that hold for it.
    properties: Vec<(Property, Vec<Schema>)>,
    /// Where in `properties` a name is.
    places: HashMap<String, usize>,
    /// The `additionalProperties` of a part, with the names it lists.
    rests: Vec<(HashSet<String>, Schema)>,
}

impl Names {
    fn add_part(&mut self, properties: Vec<Property>, rest: Option<Box<Schema>>) {
        let listed = properties.iter().map(|property| property.name.clone());
        if let Some(rest) = rest {
            self.rests.push((listed.collect(), *rest));
        }
        for mut property in properties {
            let schema = std::mem::take(&mut property.schema);
            match self.places.get(&property.name) {
                Some(place) => {
                    let (known, schemas) = &mut self.properties[*place];
                    known.required |= property.required;
                    schemas.push(schema);
                }
                None => {
                    let place = self.properties.len();
                    self.places.insert(property.name.clone(), place);
                    self.properties.push((property, vec![schema]));
                }
            }
        }
    }

    /// Hold what a part says of the names it does not list for those of the
    /// other parts. Whether it forbids one of them: then nothing could be
    /// written, which no author means, and the name stays. What several parts
    /// say is merged once for all the names they have in common. Over the bound
    /// of nodes no copy is made: the schema will be dropped.
    fn hold_rests(&mut self, nodes: &mut usize) -> bool {
        let mut forbids = false;
        let mut rests = Vec::from_iter(&self.rests);
        rests.retain(|(_, rest)| *rest != Schema::default());
        let mut merged: HashMap<Vec<usize>, Schema> = HashMap::new();
        for (property, schemas) in &mut self.properties {
            let mut held = Vec::new();
            for (place, (listed, rest)) in rests.iter().enumerate() {
                if listed.contains(&property.name) {
                    continue;
                }
                if rest.is_never() {
                    forbids = true;
                } else {
                    held.push(place);
                }
            }
            if held.is_empty() {
                continue;
            }
            if !merged.contains_key(&held) {
                let held_rests = held.iter().map(|place| &rests[*place].1);
                *nodes += held_rests.clone().map(count_nodes).sum::<usize>();
                if *nodes > SHAPE.nodes {
                    break;
                }
                let rest = merge_schemas(held_rests.cloned().collect(), nodes);
                merged.insert(held.clone(), rest);
            }
            let rest = &merged[&held];
            *nodes += count_nodes(rest);
            if *nodes > SHAPE.nodes {
                break;
            }
            schemas.push(rest.clone());
        }
        forbids
    }
}

fn merge_nested(schemas: Vec<Schema>, nodes: &mut usize) -> Option<Box<Schema>> {
    (!schemas.is_empty()).then(|| Box::new(merge_schemas(schemas, nodes)))
}

/// The schemas in `schema`, itself included.
pub(super) fn count_nodes(schema: &Schema) -> usize {
    let nested = [&schema.items, &schema.additional_properties];
    let nested = nested.into_iter().flatten().map(Box::as_ref);
    let properties = schema.properties.iter().map(|property| &property.schema);
    1 + nested.chain(properties).map(count_nodes).sum::<usize>()
}

/// The types both name; an integer is a number.
fn shared_types(types: &[String], others: &[String]) -> Vec<String> {
    let takes = |types: &[String], name: &str| {
        types
            .iter()
            .any(|other| other == name || (other == "number" && name == "integer"))
    };
    let mut shared: Vec<String> = types
        .iter()
        .filter(|name| takes(others, name))
        .cloned()
        .collect();
    for name in others {
        if takes(types, name) && !shared.contains(name) {
            shared.push(name.clone());
        }
    }
    shared
}

/// The one of two values of a keyword that says both; `None` where neither
/// does, as for two patterns.
fn tighter_value(keyword: &str, value: &Value, other: &Value) -> Option<Value> {
    if value == other {
        return Some(value.clone());
    }
    match keyword {
        "uniqueItems" | "readOnly" | "writeOnly" => return Some(Value::Bool(true)),
        "unevaluatedItems" | "unevaluatedProperties" => return None,
        _ => {}
    }
    let is_larger = match (value.as_i64(), other.as_i64()) {
        (Some(value), Some(other)) => value > other,
        _ => value.as_f64()? > other.as_f64()?,
    };
    let larger_is_tighter = if keyword.starts_with("min") || keyword == "exclusiveMinimum" {
        true
    } else if keyword.starts_with("max") || keyword == "exclusiveMaximum" {
        false
    } else {
        return None;
    };
    let kept = if is_larger == larger_is_tighter {
        value
    } else {
        other
    };
    Some(kept.clone())
}

/// Take out what a limitation says was not read.
fn leave_out_unread(schema: &mut Schema) {
    let unread: Vec<String> = schema
        .limitations
        .iter()
        .filter_map(|limitation| match limitation {
            SchemaLimitation::KeywordNotRead { keyword } => Some(keyword.clone()),
            _ => None,
        })
        .collect();
    for keyword in unread {
        match keyword.as_str() {
            "type" => schema.set_types(Vec::new()),
            "enum" => schema.enum_values.clear(),
            "additionalProperties" => schema.additional_properties = None,
            _ => {
                schema.constraints.remove(&keyword);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn merged(first: Schema, second: Schema) -> Schema {
        merge_schemas(vec![first, second], &mut 0)
    }

    fn limited(keyword: &str, value: Value) -> Schema {
        let mut schema = Schema::default();
        schema.constraints.insert(keyword.into(), value);
        schema
    }

    #[test]
    fn a_rule_of_both_is_the_tighter_one() {
        for (keyword, looser, tighter) in [
            ("minimum", json!(1), json!(2.5)),
            ("exclusiveMinimum", json!(1), json!(2)),
            ("minProperties", json!(1), json!(2)),
            ("maximum", json!(9), json!(8)),
            ("exclusiveMaximum", json!(9), json!(8)),
            ("maxItems", json!(9), json!(8)),
            ("readOnly", json!(false), json!(true)),
            (
                "maximum",
                json!(9_007_199_254_740_993_i64),
                json!(9_007_199_254_740_992_i64),
            ),
        ] {
            let (loose, tight) = (limited(keyword, looser), limited(keyword, tighter));
            assert_eq!(merged(loose.clone(), tight.clone()), tight);
            assert_eq!(merged(tight.clone(), loose), tight);
        }
        let both = merged(
            limited("format", json!("uuid")),
            limited("format", json!("date")),
        );
        assert_eq!(
            both,
            Schema {
                limitations: vec![SchemaLimitation::KeywordNotRead {
                    keyword: "format".into()
                }],
                ..Schema::default()
            }
        );
    }

    #[test]
    fn nothing_adds_nothing_and_never_leaves_nothing() {
        let rule = limited("maxLength", json!(3));
        for (first, second, both) in [
            (Schema::default(), rule.clone(), rule.clone()),
            (rule.clone(), Schema::default(), rule.clone()),
            (Schema::never(), rule.clone(), Schema::never()),
            (rule, Schema::never(), Schema::never()),
        ] {
            assert_eq!(merged(first, second), both);
        }
    }

    /// The rule for the names a part does not list is read once and copied to
    /// each of them, and no further once the bound is reached.
    #[test]
    fn no_copy_is_made_over_the_node_bound() {
        let named = |n| Property {
            name: format!("p{n}"),
            required: false,
            schema: Schema::default(),
        };
        let listed = Schema {
            properties: (0..10).map(named).collect(),
            ..Schema::default()
        };
        let rest = Schema {
            additional_properties: Some(Box::new(limited("maxLength", json!(3)))),
            ..Schema::default()
        };
        let mut nodes = SHAPE.nodes - 4;
        let both = merge_schemas(vec![listed, rest], &mut nodes);
        let is_copy = |property: &&Property| property.schema != Schema::default();
        assert_eq!(both.properties.iter().filter(is_copy).count(), 3);
        assert_eq!(nodes, SHAPE.nodes + 1, "over the bound, so it is dropped");
    }

    /// Many parts with a rule for the names of the others are one rule for each
    /// name, and a part that takes anything says nothing of them.
    #[test]
    fn the_rules_of_many_parts_for_other_names_are_held_as_one() {
        for (rest, held) in [
            (Schema::default(), Schema::default()),
            (
                limited("maxLength", json!(3)),
                limited("maxLength", json!(3)),
            ),
        ] {
            let part = |part: usize| Schema {
                properties: (0..55)
                    .map(|name| Property {
                        name: format!("p{part}_{name}"),
                        required: false,
                        schema: Schema::default(),
                    })
                    .collect(),
                additional_properties: Some(Box::new(rest.clone())),
                ..Schema::default()
            };
            let mut nodes = 0;
            let merged = merge_schemas((0..10).map(part).collect(), &mut nodes);
            assert_eq!(merged.properties.len(), 550);
            assert!(merged.properties.iter().all(|p| p.schema == held));
            assert!(nodes < 1000, "{nodes} schemas are counted");
        }
    }

    /// The second part says of `c`, which the third has, how long it is, though
    /// the first forbids every name.
    #[test]
    fn no_order_of_the_parts_changes_what_they_say() {
        let rest = |rest: Schema| Schema {
            additional_properties: Some(Box::new(rest)),
            ..Schema::default()
        };
        let named = |schema: Schema| Schema {
            properties: vec![Property {
                name: "c".into(),
                required: false,
                schema,
            }],
            ..Schema::default()
        };
        let parts = [
            rest(Schema::never()),
            rest(limited("maxLength", json!(3))),
            named(limited("minLength", json!(1))),
        ];
        let mut both = limited("maxLength", json!(3));
        both.constraints.insert("minLength".into(), json!(1));
        let expected = Schema {
            limitations: vec![SchemaLimitation::KeywordNotRead {
                keyword: "additionalProperties".into(),
            }],
            ..named(both)
        };
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let parts = order.map(|part| parts[part].clone()).to_vec();
            assert_eq!(merge_schemas(parts, &mut 0), expected, "{order:?}");
        }
    }

    #[test]
    fn an_integer_is_a_number() {
        let typed = |names: &[&str]| {
            let mut schema = Schema::default();
            schema.set_types(names.iter().map(|name| name.to_string()).collect());
            schema
        };
        for (first, second) in [
            (&["number", "null"][..], &["integer", "string"][..]),
            (&["integer", "string"], &["number", "null"]),
        ] {
            assert_eq!(merged(typed(first), typed(second)).own_types(), ["integer"]);
        }
    }
}
