//! Tests of the `--schema` contract: what a schema of the document is in it.

use super::*;
use crate::domain::functions::openapi::normalize_spec;

fn contract(spec: &ApiSpec) -> SchemaContract<'_> {
    SchemaContract {
        api: "pets".into(),
        base_url: Some("https://x/api"),
        spec,
        source: json!({"kind": "file"}),
        options: json!([{"name": "--json"}]),
    }
}

fn document(spec: &ApiSpec) -> Value {
    let operations: Vec<&Operation> = spec.operations.iter().collect();
    schema_document(&contract(spec), &operations)
}

#[test]
fn the_document_names_its_version_the_api_and_the_description() {
    let spec = normalize_spec(
        &serde_json::from_str(include_str!(
            "../../../tests/fixtures/openapi/petstore.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let value = document(&spec);
    assert_eq!(value["schema_version"], 2);
    assert_eq!(
        value["api"],
        json!({"name": "pets", "base_url": "https://x/api"})
    );
    assert_eq!(value["description"]["title"], "Petstore");
    assert_eq!(value["description"]["version"], "1.2.0");
    assert_eq!(value["description"]["source"], json!({"kind": "file"}));
    assert_eq!(value["options"], json!([{"name": "--json"}]));
    assert_eq!(value["operations"].as_array().unwrap().len(), 5);
    assert_eq!(value["warnings"], json!([]));
    let create = &value["operations"][1];
    assert_eq!(create["id"], "pets/create");
    assert_eq!(
        create["request_body"]["schema"],
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "tags": {"type": "array", "items": {"type": "string"}},
                "owner": {"type": "object", "properties": {"login": {"type": "string", "example": "octocat"}}}
            },
            "required": ["name"]
        }),
        "the whole schema, optional properties included"
    );
    assert_eq!(
        create["limitations"],
        json!([{"kind": "other_content_types", "at": "/request_body", "content_types": ["application/xml"]}])
    );
    let list = &value["operations"][0];
    assert_eq!(
        list["parameters"][1],
        json!({"name": "status", "in": "query", "required": false,
               "description": "Only pets in this state",
               "schema": {"type": "string", "enum": ["available", "sold"]},
               "example_value": null})
    );
    assert_eq!(
        list["parameters"][0]["schema"],
        json!({"type": "integer", "default": 20})
    );
    assert_eq!(list["example_command"], "kurama api pets pets/list");
}

#[test]
fn every_reduction_is_a_located_limitation() {
    let spec = normalize_spec(&json!({
        "openapi": "3.1.0",
        "info": {"title": "T", "version": "1"},
        "paths": {"/x": {"post": {
            "operationId": "x",
            "parameters": [{"name": "c", "in": "cookie"}],
            "requestBody": {"content": {"application/json": {"schema": {
                "type": "object",
                "properties": {
                    "a/b": {"type": "array", "items": {"oneOf": [{"type": "string"}, {"type": "integer"}]}},
                    "next": {"$ref": "#/components/schemas/Node"},
                    "far": {"$ref": "other.json#/Far"}
                }
            }}}},
            "responses": {"200": {"description": "ok", "content": {
                "application/json": {"schema": {"type": ["string", "null"]}},
                "text/csv": {}
            }}}
        }}},
        "components": {"schemas": {"Node": {"type": "object", "properties": {
            "next": {"$ref": "#/components/schemas/Node"}
        }}}}
    }))
    .unwrap();
    let value = document(&spec);
    let operation = &value["operations"][0];
    assert_eq!(
        operation["limitations"],
        json!([
            {"kind": "unsupported_parameter", "at": "/parameters", "detail": "cookie parameter 'c'"},
            {"kind": "first_alternative_only", "at": "/request_body/schema/properties/a~1b/items", "keyword": "oneOf", "alternatives": 2, "types": ["integer"]},
            {"kind": "cycle", "at": "/request_body/schema/properties/next/properties/next", "ref": "#/components/schemas/Node"},
            {"kind": "unresolved_ref", "at": "/request_body/schema/properties/far", "ref": "other.json#/Far"},
            {"kind": "other_content_types", "at": "/response", "content_types": ["text/csv"]}
        ])
    );
    assert_eq!(
        operation["response"]["schema"],
        json!({"type": ["string", "null"]}),
        "a type array is kept whole, not reported"
    );
    assert_eq!(
        operation["request_body"]["schema"]["properties"]["far"],
        json!({"$ref": "other.json#/Far"})
    );
    assert_eq!(value["warnings"].as_array().unwrap().len(), 2);
    for limitation in operation["limitations"].as_array().unwrap() {
        let at = limitation["at"].as_str().unwrap();
        assert!(
            operation.pointer(at).is_some(),
            "{at} points into the operation"
        );
    }
}

/// `document` as the body of one operation, and that operation as the
/// contract has it.
fn body_contract(schema: Value) -> Value {
    let spec = normalize_spec(&json!({
        "openapi": "3.1.0",
        "paths": {"/pay": {"post": {"operationId": "pay", "requestBody": {
            "content": {"application/json": {"schema": schema}}
        }}}},
        "components": {"schemas": {
            "Code": {"type": "string", "enum": ["a", "b"], "maxLength": 9},
            "Letter": {"enum": ["a", "b"]},
            "Range": {"properties": {"gte": {"type": "integer"}}}
        }}
    }))
    .unwrap();
    document(&spec)["operations"][0].clone()
}

#[test]
fn a_contract_without_limitations_has_every_rule_of_a_value() {
    let schema = json!({
        "type": "object",
        "minProperties": 1,
        "properties": {
            "kind": {"title": "Kind", "const": "card"},
            "code": {"type": "string", "pattern": "^[A-Z]{3}$", "maxLength": 3},
            "count": {"type": "integer", "format": "int32", "minimum": 1, "exclusiveMaximum": 5},
            "labels": {"additionalProperties": {"type": "string", "minLength": 1}},
            "closed": {"type": "object", "additionalProperties": false},
            "id": {"type": "string", "readOnly": true}
        },
        "required": ["kind", "note"]
    });
    let operation = body_contract(schema.clone());
    let mut expected = schema;
    expected["properties"]["kind"] = json!({"enum": ["card"]});
    expected["properties"]["labels"]["type"] = json!("object");
    expected["properties"]["note"] = json!({});
    assert_eq!(operation["request_body"]["schema"], expected);
    assert_eq!(operation["limitations"], json!([]));
    assert_eq!(
        operation["example_command"], "kurama api pets pay -d '{\"kind\":\"card\",\"note\":null}'",
        "a required name without a property is not left out"
    );
}

/// The schema of the contract for `schema`, and the kind and the subject of
/// each limitation.
fn read(schema: Value) -> (Value, Vec<String>) {
    let operation = body_contract(schema);
    let limitations = operation["limitations"].as_array().unwrap().iter();
    let named = limitations
        .map(|limitation| {
            let subject = [&limitation["keyword"], &limitation["ref"]]
                .into_iter()
                .find_map(Value::as_str)
                .unwrap_or_default();
            format!("{} {subject}", limitation["kind"].as_str().unwrap())
        })
        .collect();
    (operation["request_body"]["schema"].clone(), named)
}

/// Both parts of an `allOf` hold, whatever stands first.
#[test]
fn two_rules_for_one_value_are_the_tighter_one() {
    for (one, other, both) in [
        (
            json!({"type": "string", "minLength": 2, "maxLength": 5}),
            json!({"minLength": 1, "maxLength": 9}),
            json!({"type": "string", "minLength": 2, "maxLength": 5}),
        ),
        (
            json!({"type": "number", "minimum": 5, "exclusiveMaximum": 9.5}),
            json!({"type": "integer", "minimum": 1, "exclusiveMaximum": 20}),
            json!({"type": "integer", "minimum": 5, "exclusiveMaximum": 9.5}),
        ),
        (
            json!({"type": "integer", "minimum": 1, "exclusiveMinimum": true}),
            json!({"minimum": 5}),
            json!({"type": "integer", "minimum": 5, "exclusiveMinimum": 1}),
        ),
        (
            json!({"type": "array", "uniqueItems": true, "items": {"type": "string"}}),
            json!({"uniqueItems": false, "items": {"maxLength": 3}}),
            json!({"type": "array", "uniqueItems": true, "items": {"type": "string", "maxLength": 3}}),
        ),
        (
            json!({"enum": ["a", "b"]}),
            json!({"enum": ["b", "c"]}),
            json!({"enum": ["b"]}),
        ),
        (
            json!({"type": ["string", "null"]}),
            json!({"type": "string", "enum": ["a"]}),
            json!({"type": "string", "enum": ["a"]}),
        ),
        (
            json!({"type": ["object", "null"]}),
            json!({"properties": {"a": {"type": "string"}}}),
            json!({"type": ["object", "null"], "properties": {"a": {"type": "string"}}}),
        ),
        (
            json!({"type": "object", "properties": {"id": {"type": "string", "maxLength": 5}}}),
            json!({"required": ["id"], "properties": {"id": {"pattern": "^x", "example": "x1"}}}),
            json!({"type": "object", "required": ["id"], "properties": {
                "id": {"type": "string", "maxLength": 5, "pattern": "^x", "example": "x1"}
            }}),
        ),
        (
            json!({"type": "object", "additionalProperties": {"type": "string"}}),
            json!({"properties": {"a": {"maxLength": 3}}, "additionalProperties": {"minLength": 1}}),
            json!({
                "type": "object",
                "properties": {"a": {"type": "string", "maxLength": 3}},
                "additionalProperties": {"type": "string", "minLength": 1}
            }),
        ),
        (
            json!({"type": "object", "additionalProperties": false, "properties": {"a": {}}}),
            json!({"additionalProperties": {"type": "string"}}),
            json!({"type": "object", "additionalProperties": false, "properties": {"a": {"type": "string"}}}),
        ),
    ] {
        for parts in [json!([one, other]), json!([other, one])] {
            assert_eq!(
                read(json!({"allOf": parts})),
                (both.clone(), vec![]),
                "{parts}"
            );
        }
    }
}

#[test]
fn rules_that_no_one_value_says_are_limitations() {
    let closed = |name: &str| {
        json!({
            "type": "object",
            "properties": {name: {"type": "string"}},
            "additionalProperties": false
        })
    };
    for (one, other, both, limitation) in [
        (
            json!({"type": "string", "pattern": "^a"}),
            json!({"pattern": "b$"}),
            json!({"type": "string"}),
            "keyword_not_read pattern",
        ),
        (
            json!({"type": "integer", "multipleOf": 2}),
            json!({"multipleOf": 3}),
            json!({"type": "integer"}),
            "keyword_not_read multipleOf",
        ),
        (
            json!({"type": "string", "enum": ["a"]}),
            json!({"enum": ["b"]}),
            json!({"type": "string"}),
            "keyword_not_read enum",
        ),
        (
            json!({"type": "string", "maxLength": 3}),
            json!({"type": "integer"}),
            json!({"maxLength": 3}),
            "keyword_not_read type",
        ),
        (
            closed("a"),
            closed("b"),
            json!({"type": "object", "properties": {"a": {"type": "string"}, "b": {"type": "string"}}}),
            "keyword_not_read additionalProperties",
        ),
        (
            json!({"type": "object", "additionalProperties": false, "required": ["a"]}),
            json!({}),
            json!({"type": "object", "properties": {"a": {}}, "required": ["a"]}),
            "keyword_not_read additionalProperties",
        ),
    ] {
        for parts in [json!([one, other]), json!([other, one])] {
            assert_eq!(
                read(json!({"allOf": parts})),
                (both.clone(), vec![limitation.to_string()]),
                "{parts}"
            );
        }
    }
    let third = json!({"allOf": [{"pattern": "^a"}, {"pattern": "b$"}, {"pattern": "^a"}]});
    assert_eq!(
        read(third).0,
        json!({}),
        "a third part does not bring it back"
    );
}

#[test]
fn what_stands_beside_a_combinator_holds_too() {
    for (schema, both, limitations) in [
        (
            json!({"anyOf": [{"type": "string", "maxLength": 3}], "maxLength": 10}),
            json!({"type": "string", "maxLength": 3}),
            vec![],
        ),
        (
            json!({"enum": ["a", "b"], "const": "a"}),
            json!({"enum": ["a"]}),
            vec![],
        ),
        (
            json!({"$ref": "#/components/schemas/Code", "maxLength": 3, "description": "x"}),
            json!({"type": "string", "maxLength": 3, "enum": ["a", "b"]}),
            vec![],
        ),
        (
            json!({"$ref": "other.json#/Name", "description": "x"}),
            json!({"$ref": "other.json#/Name"}),
            vec!["unresolved_ref other.json#/Name"],
        ),
        (
            json!({"$ref": "other.json#/Name", "maxLength": 3}),
            json!({"maxLength": 3}),
            vec!["unresolved_ref other.json#/Name"],
        ),
        (
            json!({
                "allOf": [{"type": "object"}],
                "oneOf": [{"required": ["a"]}, {"required": ["b"]}],
                "anyOf": [{"properties": {"c": {"type": "string"}}}]
            }),
            json!({"type": "object", "required": ["a"], "properties": {"a": {}, "c": {"type": "string"}}}),
            vec!["first_alternative_only oneOf"],
        ),
    ] {
        assert_eq!(
            read(schema.clone()),
            (both, limitations.into_iter().map(String::from).collect()),
            "{schema}"
        );
    }
}

/// FastAPI writes an optional value as `anyOf: [X, null]`, and 3.0 has
/// `nullable`: neither is a choice between two schemas.
#[test]
fn a_schema_or_null_is_that_schema() {
    for (schema, both) in [
        (
            json!({"anyOf": [{"type": "integer", "minimum": 1}, {"type": "null"}], "default": 5}),
            json!({"type": ["integer", "null"], "minimum": 1, "default": 5}),
        ),
        (
            json!({"oneOf": [{"type": "null"}, {"$ref": "#/components/schemas/Code"}]}),
            json!({"type": ["string", "null"], "enum": ["a", "b", null], "maxLength": 9}),
        ),
        (
            json!({"allOf": [{"$ref": "#/components/schemas/Code"}], "nullable": true}),
            json!({"type": ["string", "null"], "enum": ["a", "b", null], "maxLength": 9}),
        ),
        (
            json!({"$ref": "#/components/schemas/Code", "nullable": true}),
            json!({"type": ["string", "null"], "enum": ["a", "b", null], "maxLength": 9}),
        ),
        (
            json!({"anyOf": [{"properties": {"a": {}}}, {"type": "null"}]}),
            json!({"type": ["object", "null"], "properties": {"a": {}}}),
        ),
        (
            json!({"anyOf": [{"type": "null"}]}),
            json!({"type": "null"}),
        ),
    ] {
        assert_eq!(read(schema.clone()), (both, vec![]), "{schema}");
    }
    let (_, limitations) = read(json!({"anyOf": [{"$ref": "other.json#/Name"}, {"type": "null"}]}));
    assert_eq!(
        limitations,
        [
            "unresolved_ref other.json#/Name",
            "first_alternative_only anyOf"
        ],
        "nothing says which types to put null beside"
    );
}

/// The usual way to describe the values of an enum one by one: they are all
/// the values, or none is said.
#[test]
fn alternatives_that_are_values_are_one_enum() {
    for (schema, both, limitations) in [
        (
            json!({"oneOf": [{"const": "a", "title": "A"}, {"enum": ["b", "a"], "description": "B"}]}),
            json!({"type": "string", "enum": ["a", "b"]}),
            vec![],
        ),
        (
            json!({"type": "string", "anyOf": [
                {"$ref": "#/components/schemas/Letter"}, {"const": "c"}, {"type": "null"}
            ]}),
            json!({"type": "string", "enum": ["a", "b", "c", null]}),
            vec![],
        ),
        (
            json!({"anyOf": [{"enum": ["a"]}, {"const": 1}]}),
            json!({"type": ["string", "integer"], "enum": ["a", 1]}),
            vec![],
        ),
        (
            json!({"anyOf": [{"enum": ["a"]}, {"type": "string"}]}),
            json!({"enum": ["a"]}),
            vec!["first_alternative_only anyOf"],
        ),
        (
            json!({"anyOf": [{"enum": ["a"]}, {"enum": ["bb"], "maxLength": 1}]}),
            json!({"enum": ["a"]}),
            vec!["first_alternative_only anyOf"],
        ),
    ] {
        assert_eq!(
            read(schema.clone()),
            (both, limitations.into_iter().map(String::from).collect()),
            "{schema}"
        );
    }
}

/// No list has to have every keyword: one kurama does not know is carried,
/// and is a limitation where it points into the document.
#[test]
fn a_keyword_is_carried_as_it_is_or_a_limitation() {
    let schema = json!({
        "type": "object",
        "title": "T", "x-internal": true, "$comment": "c", "xml": {"name": "n"},
        "discriminator": {"propertyName": "kind"},
        "unheardOf": 3,
        "not": {"required": ["b"]},
        "patternProperties": {"^x": {"type": "string"}},
        "dependencies": {"a": ["b"]},
        "additionalProperties": true,
        "properties": {
            "pair": {"type": "array", "prefixItems": [{"type": "string"}], "items": false},
            "old": {"type": "array", "items": [{"type": "string"}]},
            "never": false,
            "any": true
        }
    });
    let mut carried = schema.clone();
    for annotation in ["title", "x-internal", "$comment", "xml", "discriminator"] {
        carried.as_object_mut().unwrap().remove(annotation);
    }
    carried["additionalProperties"] = json!({});
    carried["properties"]["any"] = json!({});
    assert_eq!(read(schema), (carried, vec![]));

    let pointing = json!({
        "type": "object",
        "$dynamicRef": "#node",
        "patternProperties": {"^x": {"$ref": "#/components/schemas/Code"}}
    });
    assert_eq!(
        read(pointing),
        (
            json!({"type": "object"}),
            vec![
                "keyword_not_read $dynamicRef".to_string(),
                "keyword_not_read patternProperties".to_string()
            ]
        )
    );
}

/// What an alternative takes is behind its combinators, its `$ref` or the
/// keywords that only one type has.
#[test]
fn the_types_of_the_alternatives_left_out_are_named() {
    for (alternative, types) in [
        (
            json!({"allOf": [{"$ref": "#/components/schemas/Range"}]}),
            &["object"][..],
        ),
        (
            json!({"oneOf": [{"type": "string"}, {"allOf": [{"description": "x"}, {"type": "array"}]}]}),
            &["string", "array"],
        ),
        (json!({"items": {"type": "string"}}), &["array"]),
        (
            json!({"additionalProperties": {"type": "string"}}),
            &["object"],
        ),
        (json!({"type": ["integer", "null"]}), &["integer", "null"]),
        (json!({"enum": ["a", 1]}), &["string", "integer"]),
        (json!({"$ref": "other.json#/Name"}), &["any"]),
        (json!({}), &["any"]),
    ] {
        let schema = json!({"anyOf": [{"type": "boolean"}, alternative]});
        let operation = body_contract(schema);
        assert_eq!(
            operation["limitations"][0]["types"],
            json!(types),
            "{alternative}"
        );
    }
}

#[test]
fn a_depth_bound_is_reported_where_reading_stopped() {
    let schema = Schema {
        type_name: "object".into(),
        limitations: vec![SchemaLimitation::DepthBound],
        ..Schema::default()
    };
    let mut out = Vec::new();
    collect_limitations(&schema, "/response/schema", &mut out);
    assert_eq!(
        out,
        [json!({"kind": "depth_bound", "at": "/response/schema"})]
    );
    assert_eq!(schema_json(&Schema::default()), json!({}));
}
