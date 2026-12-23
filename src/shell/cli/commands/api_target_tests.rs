//! Tests of `api_target`: what a TARGET sends, and what an agent's is held to before its description is fetched.

use super::*;
use crate::adapters::config::{ApiToml, Config};
use crate::domain::types::ApiHeaders;
use crate::shell::spec_loader::parse_spec;

fn options() -> ApiRequestOptions {
    ApiRequestOptions {
        method: None,
        headers: vec![],
        data: None,
        params: vec![],
        confirm: false,
        select: None,
    }
}

/// `[api.svc]` with a path in its base URL and these further keys.
fn api_with(keys: &str) -> ApiProfile {
    toml::from_str::<ApiToml>(&format!(
        "base_url = \"https://api.example.com/v1/\"\n{keys}\n"
    ))
    .unwrap()
    .typed("svc", &Default::default())
    .unwrap()
}

#[test]
fn a_path_becomes_a_get_under_the_base_url_with_json_accept() {
    let request = build_request(&api_with(""), None, &options(), "/items", None).unwrap();
    assert_eq!(request.method, "GET");
    assert_eq!(request.url, "https://api.example.com/v1/items");
    assert_eq!(request.header("accept"), Some("application/json"));
    assert!(request.body.is_none());
}

#[test]
fn a_body_defaults_to_post_and_json_and_explicit_options_win() {
    let mut with_body = options();
    with_body.headers = vec!["X-Trace: 1".into(), "accept: text/plain".into()];
    let request = build_request(
        &api_with(""),
        None,
        &with_body,
        "/items",
        Some(b"{}".to_vec()),
    )
    .unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(request.header("content-type"), Some("application/json"));
    assert_eq!(request.header("accept"), Some("text/plain"));
    assert_eq!(request.header("x-trace"), Some("1"));

    let mut explicit = options();
    explicit.method = Some("patch".into());
    let request = build_request(&api_with(""), None, &explicit, "DELETE /items/1", None).unwrap();
    assert_eq!(request.method, "PATCH");
    let request = build_request(&api_with(""), None, &options(), "DELETE /items/1", None).unwrap();
    assert_eq!(request.method, "DELETE");
}

/// The API's `headers` go on every request, over the defaults and over
/// what an operation sets; `-H` replaces one of them by name.
#[test]
fn configured_headers_are_sent_and_an_option_replaces_them_by_name() {
    let mut configured = api_with("");
    configured.headers = ApiHeaders::new(
        [
            (
                "Accept".to_string(),
                "application/vnd.github+json".to_string(),
            ),
            ("X-Api-Version".to_string(), "1".to_string()),
        ]
        .into(),
    )
    .unwrap();
    let request = build_request(&configured, None, &options(), "/items", None).unwrap();
    assert_eq!(
        request.header("accept"),
        Some("application/vnd.github+json")
    );
    assert_eq!(request.header("x-api-version"), Some("1"));
    let mut with_header = options();
    with_header.headers = vec!["x-api-version: 2".into()];
    let request = apply_options(
        HttpRequest::new("get", "https://x/items").with_header("Accept", "text/csv"),
        &configured,
        &with_header,
    )
    .unwrap();
    assert_eq!(
        request.header("accept"),
        Some("application/vnd.github+json")
    );
    assert_eq!(request.header("x-api-version"), Some("2"));
    assert_eq!(request.headers.len(), 2);
}

#[test]
fn options_on_an_operation_request_replace_its_headers_by_name() {
    let mut with_headers = options();
    with_headers.headers = vec!["X-Trace: 2".into()];
    let request = apply_options(
        HttpRequest::new("post", "https://x/items")
            .with_header("X-Trace", "1")
            .with_header("Content-Type", "application/vnd.item+json")
            .with_body(b"{}".to_vec()),
        &api_with(""),
        &with_headers,
    )
    .unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(
        request
            .headers
            .iter()
            .filter(|(n, _)| n == "X-Trace")
            .count(),
        1
    );
    assert_eq!(request.header("x-trace"), Some("2"));
    assert_eq!(
        request.header("content-type"),
        Some("application/vnd.item+json"),
        "the operation's media type stays"
    );
    assert_eq!(request.header("accept"), Some("application/json"));
}

#[test]
fn bad_targets_and_headers_are_argument_errors() {
    assert!(matches!(
        build_request(
            &api_with(""),
            None,
            &options(),
            "items",
            None
        )
        .unwrap_err(),
        ApiError::ArgumentInvalid(message) if message.contains("TARGET")
    ));
    let mut bad_header = options();
    bad_header.headers = vec!["NoColon".into()];
    assert!(matches!(
        build_request(&api_with(""), None, &bad_header, "/x", None).unwrap_err(),
        ApiError::ArgumentInvalid(message) if message.contains("Name: value") && !message.contains("NoColon")
    ));
}

#[test]
fn paths_and_urls_are_plain_and_ids_need_the_description() {
    let without = api_with("");
    let described = api_with("openapi = \"/tmp/spec.json\"");
    for (api, target, plain) in [
        (&without, "/user", true),
        (&without, "https://x/user", true),
        (&without, "GET /user", true),
        (&without, "issues/create", false),
        (&described, "/user", true),
        (&described, "https://x/user", true),
        (&described, "GET /user", false),
        (&described, "issues/create", false),
    ] {
        let kind = target_kind(api, target);
        assert_eq!(matches!(kind, TargetKind::Plain), plain, "{target}");
    }
}

/// Every GraphQL operation is `POST <endpoint>`, so a `METHOD /path`
/// is the endpoint sent as it is, while an operation id is looked up.
#[test]
fn a_method_and_path_on_a_graphql_api_is_plain() {
    let graphql = api_with("graphql = \"/graphql\"");
    assert!(matches!(
        target_kind(&graphql, "POST /graphql"),
        TargetKind::Plain
    ));
    assert!(matches!(
        target_kind(&graphql, "query.viewer"),
        TargetKind::Operation
    ));
}

/// What the gate says of `target` with these params: `allowed`, or the
/// error's message.
fn gate(api: &ApiProfile, target: &str, param: Option<&str>, copy: Option<&ApiSpec>) -> String {
    let config = Config::parse("[agent]\ndeny_paths = [\"/v1/pets/secret*\"]\n").unwrap();
    let input = TargetInput {
        target,
        options: &options(),
        params: &param.map_or(vec![], |id| vec![("petId".into(), id.into())]),
        body: Some(b"{}".to_vec()),
    };
    let policy = config.agent.policy_for(None);
    match check_before_fetch(api, &input, Some(&policy), copy) {
        Ok(()) => "allowed".to_owned(),
        Err(error) => error.to_string(),
    }
}

const POST: &str = "the [agent] policy refuses POST is not in allow_methods";
const PATH: &str = "the [agent] policy refuses GET matches deny_paths";

#[test]
fn a_target_is_decided_by_the_copy_or_by_what_it_says_itself() {
    let public = api_with("openapi = \"https://api.example.com/spec.json\"");
    let private = api_with(
        "aws_profile = \"dev\"\nopenapi = \"https://api.example.com/spec.json\"\nopenapi_auth = true",
    );
    let document = include_bytes!("../../../../tests/fixtures/openapi/petstore.json");
    let spec = parse_spec(&public, "petstore.json", document).unwrap();
    for api in [&public, &private] {
        for (target, id, expected) in [
            ("pets/create", None, POST),
            ("pets/get", Some("secret"), PATH),
            ("pets/get", Some("1"), "allowed"),
        ] {
            assert_eq!(gate(api, target, id, Some(&spec)), expected, "{target}");
        }
        for (target, id, expected) in [
            ("post /pets", None, POST),
            ("GET /pets/{petId}", Some("secret"), PATH),
            ("GET /pets/{petId}", Some("1"), "allowed"),
            ("GET /pets/secret", None, PATH),
            ("GET /not/described", None, "allowed"),
        ] {
            for copy in [None, Some(&*spec)] {
                assert_eq!(gate(api, target, id, copy), expected, "{target}");
            }
        }
        let reserved = gate(api, "GET /pets/{+petId}", Some("secret/x"), None);
        assert_eq!(reserved, PATH);
    }
    // An id says neither the method nor the path. Fetching a public
    // description to find out takes no credential.
    assert_eq!(gate(&public, "pets/create", None, None), "allowed");
    assert_eq!(
        gate(&private, "pets/get", Some("1"), None),
        "the [agent] policy refuses an operation it cannot look up: no copy of the API \
         description is cached, and fetching it takes the API's credential"
    );
    assert_eq!(gate(&public, "pets/unknown", None, Some(&spec)), "allowed");
    assert_eq!(
        gate(&private, "pets/unknown", None, Some(&spec)),
        "operation \"pets/unknown\" is not in the API description"
    );
}

#[test]
fn a_graphql_operation_is_a_post_of_the_endpoint_without_its_schema() {
    let graphql = api_with("aws_profile = \"dev\"\ngraphql = \"/graphql\"");
    assert_eq!(gate(&graphql, "query.viewer", None, None), POST);
}

#[test]
fn the_method_option_decides_over_the_target() {
    let api = api_with("openapi = \"https://api.example.com/spec.json\"");
    let mut options = options();
    options.method = Some("delete".into());
    let input = TargetInput {
        target: "GET /pets",
        options: &options,
        params: &[],
        body: None,
    };
    let call = build_target_request(&api, &input, None).unwrap();
    assert_eq!(call.request.method, "DELETE");
    assert_eq!(call.request.url, "https://api.example.com/v1/pets");
}

#[test]
fn params_are_name_value_pairs() {
    assert_eq!(
        parse_params(&["owner=o".into(), "q=a=b".into()]).unwrap(),
        [
            ("owner".to_string(), "o".to_string()),
            ("q".to_string(), "a=b".to_string())
        ]
    );
    assert!(parse_params(&["owner".into()]).is_err());
    assert!(parse_params(&["=x".into()]).is_err());
}
