//! Tests of the reduced schema: what is followed, where it is cut and how much
//! is read for it.

use super::super::schema_keywords::READ;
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

/// The bound cuts the level that has the reference, and with the others before
/// it the reading stops before it comes there.
#[test]
fn a_reference_that_does_not_resolve_is_reported_wherever_it_stands() {
    let mut value = referring();
    let around = |inner, _| json!({"properties": {"in": inner}});
    value["deep"] = (1..MAX_SCHEMA_DEPTH).fold(json!({"$ref": "#/none"}), around);
    let deep = ("deep".to_string(), json!({"$ref": "#/deep"}));
    let others = (0..5).map(|n| (format!("p{n}"), json!({"$ref": "#/components/schemas/s0"})));
    let last: Vec<_> = others.chain([deep]).collect();
    let first: Vec<_> = last.iter().rev().cloned().collect();
    for properties in [last, first] {
        let properties: Map<String, Value> = properties.into_iter().collect();
        let start = json!({"properties": properties});
        let mut document = Document::new(&value);
        document.root_schema(&start);
        assert_eq!(document.warnings, ["$ref #/none is not resolved"]);
    }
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

/// `value` read on the last level, where nothing nested is.
fn cut(value: &Value) -> Schema {
    let around = |inner, _| json!({"properties": {"in": inner}});
    let mut schema = reduced(&(0..MAX_SCHEMA_DEPTH).fold(value.clone(), around));
    for _ in 0..MAX_SCHEMA_DEPTH {
        schema = schema.properties.remove(0).schema;
    }
    schema
}

/// Each keyword that kurama reads, in a schema that says something with it.
#[test]
fn a_rule_that_is_lost_on_the_last_level_is_named() {
    let samples = [
        json!({"$ref": "#/none"}),
        json!({"type": ["string", "null"]}),
        json!({"type": "string", "nullable": true}),
        json!({"enum": ["a", "b"], "nullable": true}),
        json!({"enum": ["a", "b"]}),
        json!({"const": "a"}),
        json!({"default": 1}),
        json!({"example": 1}),
        json!({"examples": [1]}),
        json!({"properties": {"a": {}}}),
        json!({"type": "object", "required": ["a"], "additionalProperties": true}),
        json!({"type": "object", "additionalProperties": false}),
        json!({"additionalProperties": {"type": "string"}}),
        json!({"items": {"type": "string"}}),
        json!({"items": [{"type": "string"}]}),
        json!({"allOf": [{"type": "string"}]}),
        json!({"oneOf": [{"type": "string"}]}),
        json!({"anyOf": [{"type": "string"}], "nullable": true}),
        json!({"maxLength": 3, "not": {"$ref": "#/a"}}),
    ];
    for keyword in READ {
        let has_sample = |sample: &Value| sample.get(keyword).is_some();
        assert!(samples.iter().any(has_sample), "{keyword} has a sample");
    }
    for sample in samples {
        let (whole, cut) = (reduced(&sample), cut(&sample));
        assert!(
            cut == whole || cut.limitations.contains(&SchemaLimitation::DepthBound),
            "{sample}: {cut:?}"
        );
    }
}

#[test]
fn a_schema_that_loses_nothing_on_the_last_level_is_whole() {
    for sample in [
        json!({"type": "object", "additionalProperties": true}),
        json!({"type": "object", "required": []}),
        json!({"type": "string", "required": false}),
        json!({"type": "object", "properties": {}, "additionalProperties": {}}),
        json!({"type": "array", "items": {}}),
        json!({"type": "string", "enum": ["a"], "maxLength": 3, "description": "a"}),
    ] {
        assert!(cut(&sample).limitations.is_empty(), "{sample}");
    }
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

/// The schema at `start`, with the references counted that are followed to read
/// it, and not those that are only looked at for the warnings.
fn read_unreported<'d>(document: &mut Document<'d>, start: &'d Value) -> Schema {
    document.report_unresolved(start.as_object());
    document.lookups.set(0);
    document.root_schema(start)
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
        read_unreported(&mut document, &value["components"]["schemas"]["base"]);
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
    assert!(count_nodes(&read_unreported(&mut document, start)) > 500);
    let levels = MAX_SCHEMA_DEPTH + 1;
    assert!(
        document.lookups.get() <= levels * SHAPE.nodes,
        "{} references followed",
        document.lookups.get()
    );
}

/// Annotated constants are one enum: they do not count as schemas, and none is
/// left out where other schemas reach the bound, or they do by themselves.
#[test]
fn constants_that_are_one_enum_count_as_one_schema() {
    for (others, enums, constants) in [
        (SHAPE.nodes - 2, 1, 3),
        (0, 40, SHAPE.nodes / 20),
        (0, 1, SHAPE.nodes + 1),
    ] {
        let listed: Vec<Value> = (0..constants)
            .map(|n| json!({"const": format!("c{n}"), "title": format!("Constant {n}")}))
            .collect();
        let document = json!({"unit": {"oneOf": listed}});
        let other = (0..others).map(|n| (format!("o{n}"), json!({"type": "string"})));
        let units = (0..enums).map(|n| (format!("u{n}"), json!({"$ref": "#/unit"})));
        let properties: Map<String, Value> = other.chain(units).collect();
        let start = json!({"properties": properties});
        let mut document = Document::new(&document);
        let schema = document.root_schema(&start);
        assert_eq!(document.nodes, 1 + others + enums);
        assert!(schema.limitations.is_empty(), "{enums} of {constants}");
        for unit in &schema.properties[others..] {
            assert_eq!(unit.schema.enum_values.len(), constants);
            assert!(unit.schema.limitations.is_empty());
        }
    }
}

#[test]
fn constants_are_read_once_for_every_place_that_refers_to_them() {
    let constants: Map<String, Value> = (0..30)
        .map(|n| (format!("c{n}"), json!({ "const": n })))
        .collect();
    let listed: Vec<Value> = constants
        .keys()
        .map(|name| json!({"$ref": format!("#/constants/{name}")}))
        .collect();
    let value = json!({"constants": constants, "unit": {"oneOf": listed}});
    let properties: Map<String, Value> = (0..100)
        .map(|n| (format!("u{n}"), json!({"$ref": "#/unit"})))
        .collect();
    let start = json!({"properties": properties});
    let mut document = Document::new(&value);
    let schema = read_unreported(&mut document, &start);
    assert_eq!(schema.properties[99].schema.enum_values.len(), 30);
    assert!(
        document.lookups.get() <= 100 + 3 * 30,
        "{} references followed",
        document.lookups.get()
    );
}

/// The place that is read first may be the last level, and the rule beside a
/// constant may lead back to it.
#[test]
fn constants_with_a_schema_below_them_are_the_same_in_every_order() {
    let constant = |value, rule| json!({"const": value, "allOf": [rule]});
    let unit = json!({"$ref": "#/unit"});
    let around = |inner, _| json!({"properties": {"in": inner}});
    let deep = (2..MAX_SCHEMA_DEPTH).fold(unit.clone(), around);
    for rule in [json!({"type": "string"}), unit.clone()] {
        let listed = [constant("eur", rule.clone()), constant("usd", rule)];
        let document = json!({"unit": {"oneOf": listed}});
        let [first, last] = [
            (json!({"near": unit, "to": deep}), 0),
            (json!({"at": deep, "near": unit}), 1),
        ]
        .map(|(properties, near)| {
            let start = json!({"properties": properties});
            let mut schema = Document::new(&document).root_schema(&start);
            schema.properties.remove(near).schema
        });
        assert_eq!(first, last);
        assert_eq!(first.enum_values, ["eur"]);
        assert!(!first.limitations.is_empty());
    }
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
