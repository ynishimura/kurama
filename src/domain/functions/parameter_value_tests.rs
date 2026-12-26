//! Tests of the values of one parameter: written in the query, read as text
//! and held to the schema.

use serde_json::json;

use super::*;
use crate::domain::functions::openapi::normalize_spec;
use crate::domain::types::api_spec::SchemaLimitation;

const STYLES: [ValueStyle; 3] = [
    ValueStyle::Exploded,
    ValueStyle::Brackets,
    ValueStyle::Joined(","),
];

fn parameter(name: &str, types: &[&str], style: Option<ValueStyle>) -> Parameter {
    let mut schema = Schema::default();
    schema.set_types(types.iter().map(|name| name.to_string()).collect());
    Parameter {
        name: name.into(),
        location: ParameterLocation::Query,
        required: false,
        schema,
        style,
        description: None,
    }
}

fn written(types: &[&str], style: ValueStyle, values: &[&str]) -> Result<String, String> {
    write_query_pairs(&parameter("p", types, Some(style)), values)
        .map(|pairs| pairs.join("&"))
        .map_err(|refused| refused.message)
}

/// The query parameter `p` of a document.
fn read_parameter(rest: serde_json::Value) -> Parameter {
    let mut parameter = json!({"name": "p", "in": "query"});
    let fields = parameter.as_object_mut().unwrap();
    fields.extend(rest.as_object().unwrap().clone());
    let document = json!({"openapi": "3.1.0", "paths": {"/x": {"get": {
        "parameters": [parameter]
    }}}});
    let mut spec = normalize_spec(&document).unwrap();
    spec.operations.remove(0).parameters.remove(0)
}

#[test]
fn a_list_is_written_in_the_style_of_its_parameter() {
    for (style, query) in [
        (ValueStyle::Exploded, "p=a+b&p=1&p=true"),
        (ValueStyle::Brackets, "p%5B%5D=a+b&p%5B%5D=1&p%5B%5D=true"),
        (ValueStyle::Joined(","), "p=a+b,1,true"),
        (ValueStyle::Joined("%20"), "p=a+b%201%20true"),
    ] {
        for values in [
            &[r#"["a b", 1, true]"#][..],
            &["a b", "1", "true"],
            &["a b", "[1, true]"],
        ] {
            assert_eq!(
                written(&["array"], style, values).unwrap(),
                query,
                "{style:?} {values:?}"
            );
        }
    }
}

#[test]
fn an_object_is_written_in_the_style_of_its_parameter() {
    let value = r#"{"gte": 1, "lt": "a b", "open": true}"#;
    for (style, query) in [
        (ValueStyle::Exploded, "gte=1&lt=a+b&open=true"),
        (
            ValueStyle::Brackets,
            "p%5Bgte%5D=1&p%5Blt%5D=a+b&p%5Bopen%5D=true",
        ),
        (ValueStyle::Joined(","), "p=gte,1,lt,a+b,open,true"),
        (
            ValueStyle::Joined("%7C"),
            "p=gte%7C1%7Clt%7Ca+b%7Copen%7Ctrue",
        ),
    ] {
        assert_eq!(written(&["object"], style, &[value]).unwrap(), query);
    }
}

/// The number the server reads is the one that was typed.
#[test]
fn a_number_keeps_its_digits() {
    assert_eq!(
        written(
            &["array"],
            ValueStyle::Joined(","),
            &["[12345678901234567890123, 1.10, 1e2, -0, 1E400]"]
        )
        .unwrap(),
        "p=12345678901234567890123,1.10,1e2,-0,1E400"
    );
    assert_eq!(
        written(&["object"], ValueStyle::Exploded, &[r#"{"v": 1.10}"#]).unwrap(),
        "v=1.10"
    );
}

#[test]
fn a_text_is_one_value_of_what_the_parameter_takes() {
    for (types, style, value, query) in [
        (&["array"][..], ValueStyle::Joined(","), "a,b", "p=a%2Cb"),
        (&["array"], ValueStyle::Joined(","), "[a]", "p=%5Ba%5D"),
        (&["array"], ValueStyle::Brackets, "a", "p%5B%5D=a"),
        (&["integer", "object"], ValueStyle::Brackets, "5", "p=5"),
        (&["integer", "array"], ValueStyle::Brackets, "5", "p=5"),
    ] {
        assert_eq!(written(types, style, &[value]).unwrap(), query, "{value}");
    }
    assert_eq!(
        written(&["string"], ValueStyle::Joined(","), &["a", "b"]).unwrap(),
        "p=a&p=b",
        "a parameter that takes no list repeats"
    );
}

/// JSON is no text of a query unless the description says so.
#[test]
fn an_object_or_a_list_is_written_wherever_the_schema_has_it() {
    let (object, list) = (r#"{"a":1}"#, "[1,2]");
    let types = &["string", "object", "array"];
    for (value, query) in [(object, "a=1"), (list, "p=1&p=2")] {
        assert_eq!(
            written(types, ValueStyle::Exploded, &[value]).unwrap(),
            query
        );
    }
    for types in [&["string"][..], &["object"], &["integer"]] {
        assert_eq!(
            written(types, ValueStyle::Brackets, &[object]).unwrap(),
            "p%5Ba%5D=1",
            "deepObject {types:?}"
        );
    }
    assert_eq!(
        written(&["string"], ValueStyle::Exploded, &[object]).unwrap(),
        "p=%7B%22a%22%3A1%7D",
        "a string may look like JSON"
    );
    assert_eq!(
        write_query_pairs(&parameter("p", &["object"], None), &[object]).unwrap(),
        ["p=%7B%22a%22%3A1%7D"],
        "the description gives the text"
    );
}

#[test]
fn what_no_style_has_a_form_for_is_refused() {
    let nested = "is a list, an object or null, which name=value pairs have no form for";
    let not_an_object = "the value is not a JSON object, such as {\"key\": 1}";
    for style in STYLES {
        for (type_name, value, message) in [
            (
                "array",
                "[]",
                "[] is empty, which name=value pairs have no form for",
            ),
            (
                "object",
                "{}",
                "{} is empty, which name=value pairs have no form for",
            ),
            ("array", r#"["a", ["b"]]"#, &format!("item 2 {nested}")),
            ("array", "[null]", &format!("item 1 {nested}")),
            (
                "object",
                r#"{"gte": 1, "in": [1, 2]}"#,
                &format!("\"in\" {nested}"),
            ),
            (
                "object",
                r#"{"a": 1, "a": 2}"#,
                "\"a\" is in the object twice",
            ),
            ("object", "gte=5", not_an_object),
        ] {
            assert_eq!(
                written(&[type_name], style, &[value]),
                Err(message.to_string()),
                "{style:?} {value}"
            );
        }
    }
    for (type_name, style, value, message) in [
        (
            "object",
            ValueStyle::Exploded,
            "[1]",
            "the parameter takes no JSON array",
        ),
        ("object", ValueStyle::Brackets, "[1]", not_an_object),
    ] {
        assert_eq!(
            written(&[type_name], style, &[value]),
            Err(message.to_string())
        );
    }
}

/// `created` of Stripe is a range or a time.
#[test]
fn an_alternative_left_out_counts() {
    let mut created = parameter("p", &["integer"], Some(ValueStyle::Exploded));
    created.schema.limitations = vec![SchemaLimitation::FirstAlternativeOnly {
        keyword: "anyOf",
        alternatives: 2,
        types: vec!["object".into()],
    }];
    for (value, query) in [("1700000000", "p=1700000000"), (r#"{"gte":1}"#, "gte=1")] {
        assert_eq!(write_query_pairs(&created, &[value]).unwrap(), [query]);
    }
}

#[test]
fn a_path_or_header_parameter_is_one_plain_text() {
    let simple = |types: &[&str]| Parameter {
        location: ParameterLocation::Header,
        ..parameter("p", types, Some(ValueStyle::Joined(",")))
    };
    for (types, values, text) in [
        (&["array"][..], &["1,2"][..], Ok("1,2")),
        (&["object"], &["a,1"], Ok("a,1")),
        (&["string"], &["[1,2]"], Ok("[1,2]")),
        (
            &["array"],
            &["[1,2]"],
            Err("a header parameter is no JSON: write a list as 1,2"),
        ),
        (
            &["object"],
            &[r#"{"a":1}"#],
            Err("a header parameter is no JSON: write an object as key,1"),
        ),
        (
            &["string"],
            &["1", "2"],
            Err("a header parameter takes one value, and -P gives it another"),
        ),
    ] {
        assert_eq!(
            read_plain_value(&simple(types), values),
            text.map_err(str::to_string)
        );
    }
    let content = Parameter {
        style: None,
        ..simple(&["object"])
    };
    assert_eq!(
        read_plain_value(&content, &[r#"{"a":1}"#]),
        Ok(r#"{"a":1}"#)
    );
}

/// `workflow_id` of GitHub's description: the reduced schema is one of the
/// alternatives, which says nothing of a value of the other.
#[test]
fn a_value_of_another_alternative_is_not_refused() {
    let reduced = |schema| read_parameter(json!({"schema": schema})).schema;
    for (schema, value) in [
        (
            json!({"oneOf": [{"type": "integer"}, {"type": "string"}]}),
            "ci.yml",
        ),
        (
            json!({"anyOf": [{"enum": ["a", "b"]}, {"type": "string"}]}),
            "c",
        ),
        (json!({"type": ["integer", "string"]}), "ci.yml"),
        (
            json!({"anyOf": [{"type": "integer"}, {"type": "null"}]}),
            "null",
        ),
        (
            json!({"type": "string", "enum": ["a"], "nullable": true}),
            "null",
        ),
    ] {
        assert_eq!(
            validate_value(&reduced(schema.clone()), value),
            Ok(()),
            "{schema}"
        );
    }
    for (schema, message) in [
        (
            json!({"type": ["integer", "null"]}),
            "\"ci.yml\" is not an integer",
        ),
        (
            json!({"anyOf": [{"type": "integer"}, {"type": "null"}]}),
            "\"ci.yml\" is not an integer",
        ),
        (
            json!({"oneOf": [{"type": "integer"}]}),
            "\"ci.yml\" is not an integer",
        ),
        (
            json!({"type": ["integer", "string"], "enum": [1, "a"]}),
            "\"ci.yml\" is not one of 1, a",
        ),
    ] {
        assert_eq!(
            validate_value(&reduced(schema.clone()), "ci.yml"),
            Err(message.to_string()),
            "{schema}"
        );
    }
}

#[test]
fn a_value_fits_the_type_of_its_schema() {
    for (type_name, value, fits) in [
        ("boolean", "yes", false),
        ("boolean", "true", true),
        ("number", "1.5", true),
        ("number", "x", false),
        ("integer", "-7", true),
        ("integer", "+7", true),
        ("integer", "18446744073709551616", true),
        ("integer", "-9223372036854776000", true),
        ("integer", "1.5", false),
        ("integer", "1e3", false),
        ("integer", "abc", false),
        ("integer", "", false),
        ("integer", "-", false),
        ("integer", "--1", false),
        ("integer", "1_000", false),
        ("integer", "\u{661}", false),
    ] {
        let schema = parameter("p", &[type_name], None).schema;
        assert_eq!(validate_value(&schema, value).is_ok(), fits, "{value}");
    }
    assert!(validate_value(&Schema::default(), "anything").is_ok());
}

/// Only a schema that says object or array changes how JSON is written.
#[test]
fn a_value_of_an_unknown_type_goes_out_as_it_is_typed() {
    let (object, list) = (r#"{"a":[1]}"#, "[1,2]");
    for rest in [
        json!({}),
        json!({"schema": {}}),
        json!({"schema": {"description": "x"}}),
        json!({"schema": {"$ref": "other.json#/Filter"}}),
        json!({"schema": {"anyOf": [{"type": "integer"}, {"$ref": "other.json#/Filter"}]}}),
    ] {
        let query = read_parameter(rest);
        for location in [ParameterLocation::Path, ParameterLocation::Header] {
            let plain = Parameter {
                location,
                ..query.clone()
            };
            assert_eq!(read_plain_value(&plain, &[object]), Ok(object));
            assert_eq!(read_plain_value(&plain, &[list]), Ok(list));
        }
        for (value, pair) in [
            (object, "p=%7B%22a%22%3A%5B1%5D%7D"),
            (list, "p=%5B1%2C2%5D"),
        ] {
            assert_eq!(write_query_pairs(&query, &[value]).unwrap(), [pair]);
        }
    }
    let deep = read_parameter(json!({"style": "deepObject"}));
    assert_eq!(
        write_query_pairs(&deep, &[r#"{"a":1}"#]).unwrap(),
        ["p%5Ba%5D=1"],
        "the style says that it is an object"
    );
}

/// Appwrite's `queries` are texts that are JSON.
#[test]
fn an_object_for_a_list_of_texts_is_one_of_them() {
    let object = r#"{"method":"limit"}"#;
    for items in [json!({"type": "string"}), json!({})] {
        let queries = read_parameter(json!({"schema": {"type": "array", "items": items}}));
        assert_eq!(
            write_query_pairs(&queries, &[object, "a"]).unwrap(),
            ["p=%7B%22method%22%3A%22limit%22%7D", "p=a"]
        );
    }
    let numbers = read_parameter(json!({"schema": {"items": {"type": "integer"}}}));
    assert_eq!(
        write_query_pairs(&numbers, &[object]).unwrap_err().message,
        "the parameter takes no JSON object"
    );
}

#[test]
fn a_name_with_the_brackets_of_a_list_gets_no_second_ones() {
    let expand = parameter("expand[]", &["array"], Some(ValueStyle::Brackets));
    assert_eq!(
        write_query_pairs(&expand, &[r#"["a","b"]"#]).unwrap(),
        ["expand%5B%5D=a", "expand%5B%5D=b"]
    );
}

/// What a person writes instead has the name the query has.
#[test]
fn a_refused_value_names_its_pair_in_the_query() {
    let page = json!({"type": "object", "required": ["size"], "properties": {
        "page": {"type": "integer"}, "size": {"type": "integer"}
    }});
    let list = json!({"type": "array", "items": {"type": "string"}});
    for (rest, value, name) in [
        (json!({"schema": page}), r#"{"page":[1]}"#, "page"),
        (json!({"schema": page}), r#"{"a b":1,"a b":2}"#, "a+b"),
        (json!({"schema": page}), "{}", "size"),
        (json!({"schema": page}), "3", "size"),
        (json!({"schema": {"type": "object"}}), "{}", "<key>"),
        (json!({"schema": page, "explode": false}), "{}", "p"),
        (
            json!({"schema": page, "style": "deepObject"}),
            r#"{"page":null}"#,
            "p%5Bpage%5D",
        ),
        (json!({"schema": list}), "[[1]]", "p"),
        (
            json!({"schema": list, "style": "deepObject"}),
            "[]",
            "p%5B%5D",
        ),
    ] {
        let refused = write_query_pairs(&read_parameter(rest), &[value]).unwrap_err();
        assert_eq!(refused.query_name, name, "{value}: {}", refused.message);
    }
}

#[test]
fn each_item_of_a_list_is_held_to_the_enum_of_the_items() {
    let status = json!({"schema": {"type": "array", "items": {"enum": ["new", "old", 3]}}});
    let query = read_parameter(status.clone());
    let mut header = status;
    header["in"] = json!("header");
    let header = read_parameter(header);
    for (parameter, value) in [
        (&query, "new"),
        (&query, r#"["new", 3]"#),
        (&header, "new,old"),
    ] {
        assert_eq!(validate_parameter(parameter, value), Ok(()), "{value}");
    }
    for (parameter, value) in [
        (&query, "odd"),
        (&query, r#"["new", "odd"]"#),
        (&header, "new,odd"),
    ] {
        assert_eq!(
            validate_parameter(parameter, value),
            Err("\"odd\" is not one of new, old, 3".to_string()),
            "{value}"
        );
    }
    let refused =
        |parameter: &Parameter, value: &str| validate_parameter(parameter, value).unwrap_err();
    assert_eq!(
        refused(&query, "new, old"),
        r#""new, old" is not one of new, old, 3; write several as ["new","old"]"#
    );
    assert_eq!(validate_parameter(&header, "new, old"), Ok(()));
    let mut path = header.clone();
    path.location = ParameterLocation::Path;
    assert_eq!(
        refused(&path, "new, old"),
        r#"" old" is not one of new, old, 3"#,
        "a path has the blank"
    );
    let open = json!({"type": ["array", "null"], "items": {"anyOf": [{"enum": ["a"]}, {"type": "string"}]}});
    let open = read_parameter(json!({"schema": open}));
    for value in ["b", "null"] {
        assert_eq!(validate_parameter(&open, value), Ok(()));
    }
}

/// `tweet.fields=created_at,author_id` is how such a list is documented.
#[test]
fn a_joined_list_is_text_with_its_own_delimiter_too() {
    for (style, right, wrong) in [
        ("form", "new,old", "new|old"),
        ("pipeDelimited", "new|old", "new|odd"),
        ("spaceDelimited", "new old", "new|old"),
    ] {
        let parameter = read_parameter(json!({
            "schema": {"type": "array", "items": {"enum": ["new", "old"]}},
            "style": style, "explode": false
        }));
        assert_eq!(validate_parameter(&parameter, right), Ok(()), "{style}");
        assert!(validate_parameter(&parameter, wrong).is_err(), "{style}");
    }
    let sort = read_parameter(json!({
        "schema": {"type": "array", "items": {"enum": ["name,asc", "name,desc"]}},
        "explode": false
    }));
    assert_eq!(validate_parameter(&sort, "name,asc"), Ok(()));
}
