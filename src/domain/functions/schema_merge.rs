//! Two schemas that both hold for one value, as one schema: the parts of an
//! `allOf`, what stands beside a combinator or a `$ref`, and a property that
//! two of them describe. Of a rule that both have the tighter one is kept;
//! where no one value says both, the rule is left out and a limitation names
//! it, so a value is limited the same way whichever comes first.

use serde_json::Value;

use crate::domain::types::api_spec::{Property, Schema, SchemaLimitation};

/// What `first` and `second` say together. `default` and `example`, which
/// limit nothing, are those of `first`.
pub(super) fn merge_schemas(mut first: Schema, mut second: Schema) -> Schema {
    if first == Schema::default() || second.is_never() {
        return second;
    }
    if second == Schema::default() || first.is_never() {
        return first;
    }
    let mut unread: Vec<String> = Vec::new();

    let types = match (first.own_types(), second.own_types()) {
        (types, none) | (none, types) if none.is_empty() => types,
        (types, others) => shared_types(&types, &others),
    };
    if types.is_empty() && !first.type_name.is_empty() {
        unread.push("type".into());
    }
    if first.enum_values.is_empty() {
        first.enum_values = second.enum_values;
    } else if !second.enum_values.is_empty() {
        first
            .enum_values
            .retain(|value| second.enum_values.contains(value));
        if first.enum_values.is_empty() {
            unread.push("enum".into());
        }
    }
    for (keyword, value) in second.constraints {
        let tighter = match first.constraints.get(&keyword) {
            Some(other) => tighter_value(&keyword, other, &value),
            None => Some(value),
        };
        match tighter {
            Some(value) => {
                first.constraints.insert(keyword, value);
            }
            None => unread.push(keyword),
        }
    }

    let names = |properties: &[Property]| -> Vec<String> {
        properties.iter().map(|p| p.name.clone()).collect()
    };
    let (listed, others) = (names(&first.properties), names(&second.properties));
    let first_rest = first.additional_properties.as_deref();
    let second_rest = second.additional_properties.as_deref();
    if hold_rest(first_rest, &listed, &mut second.properties)
        | hold_rest(second_rest, &others, &mut first.properties)
    {
        unread.push("additionalProperties".into());
    }
    for property in second.properties {
        match first
            .properties
            .iter_mut()
            .find(|known| known.name == property.name)
        {
            Some(known) => {
                known.required |= property.required;
                known.schema = merge_schemas(std::mem::take(&mut known.schema), property.schema);
            }
            None => first.properties.push(property),
        }
    }
    merge_nested(
        &mut first.additional_properties,
        second.additional_properties,
    );
    merge_nested(&mut first.items, second.items);

    first.default = first.default.or(second.default);
    first.example = first.example.or(second.example);
    let parts = [first.unresolved_ref.take(), second.unresolved_ref];
    let new = second
        .limitations
        .into_iter()
        .chain(
            parts
                .into_iter()
                .flatten()
                .map(|reference| SchemaLimitation::UnresolvedPart { reference }),
        )
        .chain(
            unread
                .into_iter()
                .map(|keyword| SchemaLimitation::KeywordNotRead { keyword }),
        );
    for limitation in new {
        if !first.limitations.contains(&limitation) {
            first.limitations.push(limitation);
        }
    }
    first.set_types(types);
    leave_out_unread(&mut first);
    first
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
    let is_larger = value.as_f64()? > other.as_f64()?;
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

/// What a schema says of the names it does not list (`rest`), held for those
/// of the other schema. Whether it forbids one of them: then nothing could be
/// written, which no author means, and the name stays.
fn hold_rest(rest: Option<&Schema>, listed: &[String], others: &mut [Property]) -> bool {
    let Some(rest) = rest else { return false };
    let mut apart = others
        .iter_mut()
        .filter(|property| !listed.contains(&property.name))
        .peekable();
    if rest.is_never() {
        return apart.peek().is_some();
    }
    for property in apart {
        let own = std::mem::take(&mut property.schema);
        property.schema = merge_schemas(own, rest.clone());
    }
    false
}

fn merge_nested(first: &mut Option<Box<Schema>>, second: Option<Box<Schema>>) {
    *first = match (first.take(), second) {
        (Some(one), Some(other)) => Some(Box::new(merge_schemas(*one, *other))),
        (one, other) => one.or(other),
    };
}

/// Take out what a limitation says was not read, so that a third schema does
/// not bring half of it back.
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
        ] {
            let (loose, tight) = (limited(keyword, looser), limited(keyword, tighter));
            assert_eq!(merge_schemas(loose.clone(), tight.clone()), tight);
            assert_eq!(merge_schemas(tight.clone(), loose), tight);
        }
        let both = merge_schemas(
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
            assert_eq!(merge_schemas(first, second), both);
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
            assert_eq!(
                merge_schemas(typed(first), typed(second)).own_types(),
                ["integer"]
            );
        }
    }
}
