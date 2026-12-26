//! Tests of the request an operation and its `-P` values make.

use super::*;
use crate::domain::types::api_spec::{Parameter, Property, RequestBody, Schema, ValueStyle};
use serde_json::json;

fn schema(type_name: &str) -> Schema {
    Schema {
        type_name: type_name.into(),
        ..Schema::default()
    }
}

fn parameter(name: &str, location: ParameterLocation, required: bool, schema: Schema) -> Parameter {
    Parameter {
        name: name.into(),
        location,
        required,
        schema,
        style: Some(match location {
            ParameterLocation::Query => ValueStyle::Exploded,
            ParameterLocation::Path | ParameterLocation::Header => ValueStyle::Joined(","),
        }),
        description: None,
    }
}

fn create_issue() -> Operation {
    Operation {
        id: "issues/create".into(),
        has_operation_id: true,
        method: "POST".into(),
        path: "/repos/{owner}/{repo}/issues".into(),
        summary: Some("Create an issue".into()),
        description: None,
        tags: vec!["issues".into()],
        scopes: vec!["repo".into()],
        parameters: vec![
            parameter("owner", ParameterLocation::Path, true, schema("string")),
            parameter("repo", ParameterLocation::Path, true, schema("string")),
            parameter(
                "state",
                ParameterLocation::Query,
                false,
                Schema {
                    enum_values: vec![json!("open"), json!("closed")],
                    ..schema("string")
                },
            ),
            parameter(
                "per_page",
                ParameterLocation::Query,
                false,
                schema("integer"),
            ),
            parameter(
                "X-GitHub-Api-Version",
                ParameterLocation::Header,
                false,
                schema("string"),
            ),
        ],
        response: None,
        request_body: Some(RequestBody {
            content_type: "application/json".into(),
            other_content_types: vec![],
            encoding: Default::default(),
            required: true,
            schema: Schema {
                properties: vec![Property {
                    name: "title".into(),
                    required: true,
                    schema: schema("string"),
                }],
                ..schema("object")
            },
            description: None,
        }),
        deprecated: false,
        external_docs: None,
        unsupported: vec![],
        graphql: None,
    }
}

/// The request of `-P name=value` pairs.
fn build(
    base_url: &str,
    operation: &Operation,
    pairs: &[(&str, &str)],
    body: Option<Vec<u8>>,
) -> Result<HttpRequest, OperationRequestError> {
    let params: Vec<(String, String)> = pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    build_operation_request(
        base_url,
        operation,
        &place_values(operation, &params)?,
        body,
    )
}

#[test]
fn parameters_go_to_the_path_the_query_and_the_headers() {
    let request = build(
        "https://api.github.com/",
        &create_issue(),
        &[
            ("owner", "octo cat"),
            ("repo", "hello/world"),
            ("state", "open"),
            ("per_page", "5"),
            ("x-github-api-version", "2022-11-28"),
        ],
        Some(b"{\"title\":\"x\"}".to_vec()),
    )
    .unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(
        request.url,
        "https://api.github.com/repos/octo%20cat/hello%2Fworld/issues?state=open&per_page=5"
    );
    assert_eq!(
        request.header("X-GitHub-Api-Version"),
        Some("2022-11-28"),
        "header names match case-insensitively and keep the document's spelling"
    );
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.body.as_deref(), Some(&b"{\"title\":\"x\"}"[..]));
}

/// RFC 6570 reserved expansion (`{+name}`, Google Discovery): `/`, `!`
/// and the other reserved characters go as they are; a space or `%`
/// is still encoded.
#[test]
fn a_template_takes_the_value_where_the_name_is() {
    let fill = |value| fill_path_parameter("/{a}/{+a}/{b}", "a", value);
    assert_eq!(fill("x/y"), "/x%2Fy/x/y/{b}");
    assert_eq!(fill("{b}"), "/%7Bb%7D/%7Bb%7D/{b}");
    assert_eq!(fill("x?y#z"), "/x%3Fy%23z/x%3Fy%23z/{b}");
}

/// `DELETE /users/{id}/sessions/{sid}` without its last part is
/// `DELETE /users/{id}/sessions/`, and with `..` in its place
/// `DELETE /users/{id}/`.
#[test]
fn a_path_parameter_never_makes_the_path_of_another_operation() {
    let session = |path: &str, id: &str, sid: &str| {
        let operation = Operation {
            path: path.into(),
            parameters: vec![
                parameter("id", ParameterLocation::Path, true, schema("string")),
                parameter("sid", ParameterLocation::Path, true, schema("string")),
            ],
            request_body: None,
            ..create_issue()
        };
        let given = [("id", id), ("sid", sid)];
        build("https://api.example.com", &operation, &given, None)
            .map(|request| request.url)
            .map_err(|error| error.to_string())
    };
    let template = "/users/{id}/sessions/{sid}";
    for (path, id, sid, named) in [
        (template, "", "x", "id"),
        (template, "1", "", "sid"),
        // An unset variable at the end of a resource name.
        ("/v1/{+id}:{sid}", "/", "x", "id"),
        ("/v1/{sid}/{+id}", "projects/p/secrets/", "x", "id"),
        ("/v1/{sid}/{+id}", "projects//secrets", "x", "id"),
        // The value shares its part of the path with other text.
        ("/v1/{+id}:{sid}", "ops/", "x", "id"),
        ("/users/{id}:{sid}", "", "x", "id"),
        ("/users({id})/{sid}", "", "x", "id"),
    ] {
        let refused = session(path, id, sid).unwrap_err();
        let start = format!("parameter {named}: the value leaves a part of the path empty");
        assert!(refused.starts_with(&start), "{path}: {refused}");
    }
    for (path, id, sid) in [
        (template, "1", "."),
        (template, "1", ".."),
        (template, "1", "../.."),
        (template, "1", "a/.."),
        ("/v1/{+id}/{sid}", "a/../b", "x"),
        ("/v1/{+id}/{sid}", "a/..;/b", "x"),
        ("/v1/{id}{sid}", ".", "."),
    ] {
        let refused = session(path, id, sid).unwrap_err();
        assert!(
            refused.ends_with("the value makes a `.` or `..` segment of the path"),
            "{path}: {refused}"
        );
    }
    assert_eq!(
        session("/v1/{+id}/{sid}", "a/:b", "x").unwrap(),
        "https://api.example.com/v1/a/:b/x"
    );
    for (id, sid, sent) in [
        ("..1", "a.b..", "..1/sessions/a.b.."),
        ("a/b", "dir/", "a%2Fb/sessions/dir%2F"),
        ("1", "%2e%2e", "1/sessions/%252e%252e"),
    ] {
        assert_eq!(
            session(template, id, sid).unwrap(),
            format!("https://api.example.com/users/{sent}")
        );
    }
}

#[test]
fn a_reserved_expansion_keeps_reserved_characters() {
    let operation = Operation {
        path: "/v1/{+resourceName}/values/{range}".into(),
        parameters: vec![
            parameter(
                "resourceName",
                ParameterLocation::Path,
                true,
                schema("string"),
            ),
            parameter("range", ParameterLocation::Path, true, schema("string")),
        ],
        request_body: None,
        ..create_issue()
    };
    let request = build(
        "https://people.googleapis.com",
        &operation,
        &[
            ("resourceName", "people/me!A1:B2 x%"),
            ("range", "Sheet1!A1"),
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        request.url,
        "https://people.googleapis.com/v1/people/me!A1:B2%20x%25/values/Sheet1%21A1"
    );
}

#[test]
fn missing_required_inputs_are_listed_and_nothing_is_built() {
    let error = build(
        "https://api.github.com",
        &create_issue(),
        &[("owner", "o")],
        None,
    )
    .unwrap_err();
    assert_eq!(
        error,
        OperationRequestError::Missing {
            operation: "issues/create".into(),
            missing: vec!["-P repo=<value>".into(), "a request body (-d)".into()],
        }
    );
    assert_eq!(
        error.to_string(),
        "operation issues/create needs -P repo=<value>, a request body (-d)"
    );
}

#[test]
fn unknown_parameters_and_bad_values_are_refused() {
    let unknown = build(
        "https://x",
        &create_issue(),
        &[("owner", "o"), ("repo", "r"), ("labels", "a")],
        Some(vec![]),
    )
    .unwrap_err();
    assert!(
        matches!(&unknown, OperationRequestError::UnknownParameter { name, known } if name == "labels" && known.len() == 5),
        "{unknown:?}"
    );
    assert!(unknown.to_string().contains("owner, repo, state"));
    for (name, value, expected) in [
        ("state", "closd", "\"closd\" is not one of open, closed"),
        ("per_page", "many", "\"many\" is not an integer"),
    ] {
        let error = build(
            "https://x",
            &create_issue(),
            &[("owner", "o"), ("repo", "r"), (name, value)],
            Some(vec![]),
        )
        .unwrap_err();
        assert_eq!(
            error,
            OperationRequestError::InvalidValue {
                name: name.into(),
                message: expected.into()
            }
        );
    }
}

#[test]
fn unsupported_operations_are_refused_before_anything_else() {
    let mut upload = create_issue();
    upload.unsupported = vec!["formData parameter 'file'".into()];
    let error = build("https://x", &upload, &[], None).unwrap_err();
    assert_eq!(
        error.to_string(),
        "operation issues/create needs formData parameter 'file' which kurama does not send"
    );
}

#[test]
fn a_repeated_query_parameter_is_appended() {
    let mut operation = create_issue();
    operation.request_body = None;
    operation.parameters.push(parameter(
        "labels",
        ParameterLocation::Query,
        false,
        schema("array"),
    ));
    let request = build(
        "https://x/api/",
        &operation,
        &[
            ("owner", "o"),
            ("repo", "r"),
            ("labels", "a"),
            ("labels", "b"),
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        request.url,
        "https://x/api/repos/o/r/issues?labels=a&labels=b"
    );
    assert!(request.header("content-type").is_none());
}

/// An operation with `id` in its path, its query and a header.
fn same_names() -> Operation {
    Operation {
        path: "/same/{id}".into(),
        parameters: vec![
            parameter("id", ParameterLocation::Path, true, schema("string")),
            parameter("id", ParameterLocation::Query, false, schema("string")),
            parameter("id", ParameterLocation::Header, false, schema("string")),
        ],
        request_body: None,
        ..create_issue()
    }
}

/// OpenAPI tells parameters apart by name and place.
#[test]
fn each_value_goes_to_the_next_parameter_of_its_name() {
    let mut operation = same_names();
    operation.parameters[1].required = true;
    let build = |values: &[(&str, &str)]| build("https://x", &operation, values, None);
    assert_eq!(
        build(&[("id", "1")]).unwrap_err().to_string(),
        "operation issues/create needs -P id=<value> (query)",
        "the query parameter has no value yet"
    );
    assert_eq!(
        build(&[("id", "1"), ("id", "2")]).unwrap().url,
        "https://x/same/1?id=2"
    );
    let all = build(&[("id", "1"), ("id", "2"), ("id", "3"), ("id", "4")]).unwrap();
    assert_eq!(
        (all.url.as_str(), all.header("id")),
        ("https://x/same/1?id=2&id=4", Some("3")),
        "a query parameter repeats"
    );
}

/// A field of the explorer is one parameter, whatever its name.
#[test]
fn a_value_is_of_the_parameter_at_its_place() {
    let operation = same_names();
    let build =
        |values: &[(usize, String)]| build_operation_request("https://x", &operation, values, None);
    assert_eq!(
        build(&[(1, "99".into())]).unwrap_err().to_string(),
        "operation issues/create needs -P id=<value> (path)"
    );
    let request = build(&[(0, "1".into()), (2, "3".into())]).unwrap();
    assert_eq!(
        (request.url.as_str(), request.header("id")),
        ("https://x/same/1", Some("3"))
    );
}

#[test]
fn values_have_names_only_where_the_names_give_them_back() {
    let operation = same_names();
    for (places, names) in [
        (&[0][..], Ok(1)),
        (&[0, 1], Ok(2)),
        (&[0, 1, 2], Ok(3)),
        (&[0, 2], Err("id".to_string())),
        (&[1], Err("id".to_string())),
    ] {
        let values: Vec<(usize, String)> = places
            .iter()
            .map(|index| (*index, format!("v{index}")))
            .collect();
        let named = name_values(&operation, &values);
        assert_eq!(named.clone().map(|named| named.len()), names, "{places:?}");
        if let Ok(named) = named {
            assert_eq!(place_values(&operation, &named), Ok(values));
        }
    }
}

/// `-H` or the URL sets these, so the description's own are not listed.
#[test]
fn a_header_of_the_call_is_no_parameter() {
    for (name, message) in [
        (
            "Accept",
            "\"Accept\" is no parameter for -P: write -H 'Accept: <value>'",
        ),
        (
            "authorization",
            "\"authorization\" is no parameter for -P: the credential of the [api.*] section fills it, where it has one, over -H 'authorization: <value>'",
        ),
        (
            "host",
            "\"host\" is no parameter for -P: it is the host of the URL",
        ),
    ] {
        let error = build("https://x", &create_issue(), &[(name, "x")], None).unwrap_err();
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_query_value_without_a_form_names_the_call_to_write() {
    let mut operation = same_names();
    operation.path = "/same/{id}?kind=a#x".into();
    let place = operation
        .parameters
        .iter()
        .position(|p| p.location == ParameterLocation::Query)
        .unwrap();
    operation.parameters[place].schema = schema("array");
    let refused = |operation: &Operation, values: &[(usize, String)]| {
        build_operation_request("https://x", operation, values, None).unwrap_err()
    };
    let list = (place, "[]".to_string());
    assert_eq!(
        refused(&operation, &[(1 - place, "a b".into()), list.clone()]),
        OperationRequestError::InvalidQueryValue {
            name: "id".into(),
            message: "[] is empty, which name=value pairs have no form for".into(),
            target: "POST /same/a%20b?kind=a&id=<value>".into(),
        }
    );
    for (path, written) in [
        ("/same/{id}", "POST /same/<id>?id=<value>"),
        ("/same/{+id}?id={id}", "POST /same/<id>?id=<value>"),
    ] {
        operation.path = path.into();
        assert!(
            matches!(
                refused(&operation, std::slice::from_ref(&list)),
                OperationRequestError::InvalidQueryValue { target, .. } if target == written
            ),
            "{path}"
        );
    }
}

#[test]
fn a_second_value_that_no_parameter_takes_is_refused() {
    for (name, place) in [("owner", "path"), ("X-GitHub-Api-Version", "header")] {
        let error = build(
            "https://x",
            &create_issue(),
            &[("owner", "o"), ("repo", "r"), (name, "v1"), (name, "v2")],
            Some(vec![]),
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "parameter {name}: a {place} parameter takes one value, and -P gives it another"
            )
        );
    }
}

/// Descriptions that tell operations apart by a fixed query or, as those
/// converted from AWS models, by a fragment (`/#Action=ListUsers`).
#[test]
fn a_query_in_the_template_goes_on_and_a_fragment_is_not_sent() {
    for (path, url) in [
        ("/search?kind=a", "https://x/v1/search?kind=a&q=b+c"),
        ("/search?kind={kind}", "https://x/v1/search?kind=k&q=b+c"),
        ("/#Action=ListUsers", "https://x/v1/?q=b+c"),
        ("/{kind}#uploads", "https://x/v1/k?q=b+c"),
    ] {
        let operation = Operation {
            path: path.into(),
            parameters: vec![
                parameter("kind", ParameterLocation::Path, true, schema("string")),
                parameter("q", ParameterLocation::Query, true, schema("string")),
            ],
            request_body: None,
            ..create_issue()
        };
        let values = [("kind", "k"), ("q", "b c")];
        let request = build("https://x/v1", &operation, &values, None).unwrap();
        assert_eq!(request.url, url);
    }
}

/// The template of a query parameter is not a second place for its value.
#[test]
fn a_query_parameter_named_in_the_template_is_written_once() {
    for (path, values, url) in [
        (
            "/r?kind=a&day={day}",
            &[("day", "mon")][..],
            "https://x/r?kind=a&day=mon",
        ),
        ("/r?kind=a&day={day}", &[], "https://x/r?kind=a"),
        (
            "/r?day={day}",
            &[("day", "{day}")],
            "https://x/r?day=%7Bday%7D",
        ),
        ("/r?day={day}", &[], "https://x/r"),
    ] {
        let operation = Operation {
            path: path.into(),
            parameters: vec![parameter(
                "day",
                ParameterLocation::Query,
                false,
                schema("string"),
            )],
            request_body: None,
            ..create_issue()
        };
        assert_eq!(
            build("https://x", &operation, values, None).unwrap().url,
            url
        );
    }
}
