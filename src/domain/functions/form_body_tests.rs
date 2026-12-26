use super::*;
use crate::domain::functions::openapi::normalize_spec;
use std::collections::BTreeMap;

fn body(encoding: &[(&str, Option<ValueStyle>)]) -> RequestBody {
    let encoding = encoding
        .iter()
        .map(|(name, style)| (name.to_string(), *style));
    RequestBody {
        content_type: "application/x-www-form-urlencoded".into(),
        other_content_types: vec![],
        encoding: encoding.collect::<BTreeMap<_, _>>(),
        required: true,
        schema: Default::default(),
        description: None,
    }
}

fn written(body: &RequestBody, json: &str) -> Result<String, String> {
    let form = write_form(body, json.as_bytes()).expect("a JSON object");
    form.map(|form| String::from_utf8(form).unwrap())
}

/// The media type of the request decides, and the `encoding` of the form counts
/// also where the description has another media type first.
#[test]
fn a_request_has_a_form_where_it_says_so() {
    let document = serde_json::json!({
        "openapi": "3.1.0",
        "paths": {"/notes": {"post": {"requestBody": {"content": {
            "application/json": {},
            "application/x-www-form-urlencoded": {
                "encoding": {"tags": {"style": "deepObject", "explode": true}},
            },
        }}}}},
    });
    let spec = normalize_spec(&document).unwrap();
    let json = r#"{"tags": ["a"]}"#;
    for (content_type, body) in [
        ("application/x-www-form-urlencoded", "tags%5B%5D=a"),
        ("application/json", json),
    ] {
        let request = HttpRequest::new("POST", "https://api.example.com/notes")
            .with_header("Content-Type", content_type)
            .with_body(json.as_bytes().to_vec());
        let written = write_form_body(request, &spec.operations[0]).unwrap();
        assert_eq!(written.body.as_deref(), Some(body.as_bytes()));
    }
}

#[test]
fn an_object_is_the_pairs_of_a_form() {
    for (json, form) in [
        (
            r#"{"amount": 100, "currency": "jpy"}"#,
            "amount=100&currency=jpy",
        ),
        // A number keeps its digits, and a text is encoded.
        (
            r#"{"n": 1.50, "big": 12345678901234567890}"#,
            "n=1.50&big=12345678901234567890",
        ),
        (r#"{"a b": "x&y=1 é"}"#, "a+b=x%26y%3D1+%C3%A9"),
        (r#"{"on": true, "off": null}"#, "on=true&off="),
        (r#"{"tags": ["a", "b"]}"#, "tags=a&tags=b"),
        (r#"{"metadata": {"order": 1}}"#, "metadata%5Border%5D=1"),
        (
            r#"{"items": [{"price": "p", "tax": ["t", "u"]}, 2]}"#,
            "items%5B0%5D%5Bprice%5D=p&items%5B0%5D%5Btax%5D%5B%5D=t\
             &items%5B0%5D%5Btax%5D%5B%5D=u&items%5B1%5D=2",
        ),
        ("{}", ""),
    ] {
        assert_eq!(written(&body(&[]), json), Ok(form.into()), "{json}");
    }
}

#[test]
fn the_encoding_of_the_description_decides_how_a_member_is_written() {
    let body = body(&[
        ("expand", Some(ValueStyle::Brackets)),
        ("ids[]", Some(ValueStyle::Brackets)),
        ("range", Some(ValueStyle::Exploded)),
        ("ids", Some(ValueStyle::Joined(","))),
        ("filter", None),
    ]);
    for (json, form) in [
        (r#"{"expand": ["a", "b"]}"#, "expand%5B%5D=a&expand%5B%5D=b"),
        // A name that says it is a list gets no second `[]`.
        (r#"{"ids[]": ["a", "b"]}"#, "ids%5B%5D=a&ids%5B%5D=b"),
        (r#"{"range": {"gte": 1, "lt": 5}}"#, "gte=1&lt=5"),
        (r#"{"range": [1, 2]}"#, "range=1&range=2"),
        (r#"{"ids": [1, 2]}"#, "ids=1,2"),
        (r#"{"ids": 1}"#, "ids=1"),
        (
            r#"{"filter": {"a": [1]}}"#,
            "filter=%7B%22a%22%3A+%5B1%5D%7D",
        ),
    ] {
        assert_eq!(written(&body, json), Ok(form.into()), "{json}");
    }
    for (json, message) in [
        (
            r#"{"range": {"in": [1]}}"#,
            r#""range": "in" is a list, an"#,
        ),
        (r#"{"range": {}}"#, r#""range": {} is empty"#),
        (r#"{"ids": []}"#, r#""ids": [] is empty"#),
        (r#"{"ids": [1, [2]]}"#, r#""ids": item 2 is a list, an"#),
    ] {
        let refused = written(&body, json).unwrap_err();
        assert!(refused.starts_with(message), "{refused}");
    }
}

#[test]
fn an_empty_list_has_no_pair() {
    for json in [r#"{"tags": []}"#, r#"{"a": {"tags": {}}}"#] {
        let refused = written(&body(&[]), json).unwrap_err();
        assert!(
            refused.contains("tags") && refused.contains("is empty"),
            "{refused}"
        );
    }
}

/// A form cannot begin with a brace, so such a text is JSON with a mistake.
#[test]
fn an_object_that_cannot_be_read_is_refused() {
    let deep = format!("{{\"a\": {}1{}}}", "[".repeat(5_000), "]".repeat(5_000));
    for json in [
        r#"{"a": 1,}"#,
        r#" {"a": 1} x"#,
        r#"{"a": "\ud800"}"#,
        deep.as_str(),
    ] {
        let refused = written(&body(&[]), json).unwrap_err();
        assert!(refused.starts_with("not a JSON object: "), "{refused}");
    }
}

#[test]
fn a_body_that_is_no_object_is_not_written() {
    for given in ["amount=100&currency=jpy", "[1]", "\"text\"", ""] {
        assert_eq!(write_form(&body(&[]), given.as_bytes()), None, "{given}");
    }
}

#[test]
fn a_media_type_is_read_without_its_parameters() {
    assert!(is_form("application/x-www-form-urlencoded"));
    assert!(is_form("Application/X-WWW-Form-Urlencoded ; charset=UTF-8"));
    assert!(!is_form("multipart/form-data"));
}
