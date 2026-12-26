//! Tests of `api_target`: what a TARGET sends, and what an agent's is held to before its description is fetched.

use super::*;
use crate::adapters::config::{ApiToml, Config};
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::types::ApiHeaders;
use crate::domain::types::approval::Answer;
use crate::shell::spec_loader::parse_spec;

fn options() -> ApiRequestOptions {
    ApiRequestOptions {
        method: None,
        headers: vec![],
        data: None,
        params: vec![],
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

/// A front end for several hosts can give the request to the one that `Host`
/// names, so beside a credential only the configuration names it.
#[test]
fn a_host_beside_a_credential_is_the_configurations_to_name() {
    let mut with_host = options();
    with_host.headers = vec!["host: other.example".into()];
    let send = |api: &ApiProfile, options: &ApiRequestOptions| {
        apply_options(HttpRequest::new("get", "https://x/items"), api, options)
    };
    let public = api_with("");
    let sent = send(&public, &with_host).unwrap();
    assert_eq!(sent.header("host"), Some("other.example"));

    let mut signed = api_with("aws_profile = \"dev\"");
    let mut keyed = api_with("");
    keyed.auth = Some("svc".into());
    for api in [&signed, &keyed] {
        let refused = send(api, &with_host).unwrap_err().to_string();
        assert!(refused.contains("headers of [api.svc]"), "{refused}");
    }
    signed.headers =
        ApiHeaders::new([("Host".to_string(), "abc.example".to_string())].into()).unwrap();
    let sent = send(&signed, &options()).unwrap();
    assert_eq!(sent.header("host"), Some("abc.example"));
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
        assert_eq!(matches!(kind, TargetKind::Plain(_)), plain, "{target}");
    }
}

/// A second call is no way to see the answer of a write.
#[test]
fn a_call_that_may_change_something_is_a_write() {
    let call = |method: &str, graphql: Option<&str>| {
        TargetRequest {
            request: HttpRequest::new(method, "https://api.example.com/v1/x"),
            route: None,
            graphql: graphql.map(str::to_owned),
        }
        .unprinted()
    };
    for (method, graphql) in [("GET", None), ("HEAD", None), ("POST", Some("query"))] {
        assert_eq!(call(method, graphql), Unprinted::Read, "{method}");
    }
    for (method, graphql) in [("POST", None), ("DELETE", None), ("POST", Some("mutation"))] {
        assert_eq!(call(method, graphql), Unprinted::Write, "{method}");
    }
}

/// Every GraphQL operation is `POST <endpoint>`, so a `METHOD /path`
/// is the endpoint sent as it is, while an operation id is looked up.
#[test]
fn a_method_and_path_on_a_graphql_api_is_plain() {
    let graphql = api_with("graphql = \"/graphql\"");
    assert!(matches!(
        target_kind(&graphql, "POST /graphql"),
        TargetKind::Plain(_)
    ));
    assert!(matches!(
        target_kind(&graphql, "query.viewer"),
        TargetKind::Operation
    ));
}

/// What a call names is described by the same word: a path by the method the
/// call would have, and without what the call has in its query.
#[test]
fn a_target_that_is_read_about_names_the_operation_the_call_does() {
    let api = api_with("openapi = \"/petstore.json\"");
    let document = br#"{"openapi": "3.0.0", "info": {"title": "t", "version": "1"}, "paths": {
        "/pets": {"get": {"operationId": "list"}, "post": {"operationId": "create"}},
        "/find?kind=pet": {"get": {"operationId": "find"}},
        "/pets/{id}": {"get": {"operationId": "get"}}}}"#;
    let spec = parse_spec(&api, "/petstore.json", document).unwrap();
    let (plain, mut put, mut body) = (options(), options(), options());
    put.method = Some("post".into());
    body.data = Some("@-".into());
    let read = |target: &str, options: &ApiRequestOptions| {
        find_target_operation(&api, &spec, target, options)
            .map(|operation| operation.id.clone())
            .map_err(|error| error.to_string())
    };
    for (target, options, id) in [
        ("create", &plain, "create"),
        ("CREATE", &plain, "create"),
        ("GET /pets/{id}", &plain, "get"),
        ("/pets", &plain, "list"),
        ("/pets?limit=1", &plain, "list"),
        ("/pets", &put, "create"),
        ("/pets", &body, "create"),
        // These say their own method.
        ("GET /pets", &put, "list"),
        ("list", &body, "list"),
        ("/find?kind=pet", &plain, "find"),
    ] {
        assert_eq!(read(target, options).as_deref(), Ok(id), "{target}");
    }
    assert_eq!(
        read("/pets/1?key=secret", &plain).unwrap_err(),
        "operation \"GET /pets/1\" is not in the API description; did you mean get, list?"
    );
    assert_eq!(
        read("https://api.example.com/v1/secret", &plain).unwrap_err(),
        "TARGET is a URL, which names no operation; `kurama api svc --ops` lists them"
    );
}

const POST: &str = "the [agent] policy refuses this call: POST is not in allow_methods; the \
                    person at this Mac did not agree";
const PATH: &str = "the [agent] policy refuses this call: GET matches deny_paths; the person at \
                    this Mac did not agree";
const UNDECIDED: &str = "the [agent] policy cannot decide on an operation that no cached API \
                         description has, and fetching one takes the API's credential";

/// `policy` where the person says no to what it refuses.
fn gate_of(policy: AgentPolicy) -> ApiGate {
    ApiGate::new(Some(policy), CallWords::default(), |_| Answer::No)
}

/// What the check before the fetch says of `target`, with `id` as its
/// `petId`: `allowed`, or the error's messages.
fn check(api: &ApiProfile, target: &str, id: Option<&str>, copy: Option<&ApiSpec>) -> String {
    let config = Config::parse("[agent]\ndeny_paths = [\"/v1/pets/secret*\"]\n").unwrap();
    let is_write = target.contains("create") || target.starts_with("post");
    let params: Vec<_> = id
        .map(|id| ("petId".to_owned(), id.to_owned()))
        .into_iter()
        .collect();
    let input = TargetInput {
        target,
        options: &options(),
        params: &params,
        body: is_write.then(|| b"{\"name\":\"x\"}".to_vec()),
    };
    let gate = gate_of(config.agent.policy_for(None));
    match check_before_fetch(api, &input, None, false, &gate, copy) {
        Ok(()) => "allowed".to_owned(),
        Err(error) => format!("{error:#}"),
    }
}

/// An operationId says neither its method nor its path. An old copy may be
/// wrong about them, so it decides only where fetching the description takes
/// the credential; a public one is fetched to find out, whatever the target is.
#[test]
fn a_target_is_decided_by_what_it_says_itself_or_by_a_private_copy() {
    let public = api_with("openapi = \"https://api.example.com/spec.json\"");
    let private = api_with(
        "aws_profile = \"dev\"\nopenapi = \"https://api.example.com/spec.json\"\nopenapi_auth = true",
    );
    let document = include_bytes!("../../../../tests/fixtures/openapi/petstore.json");
    let spec = parse_spec(&public, "petstore.json", document).unwrap();
    for (target, id, expected) in [
        ("pets/create", None, POST),
        ("pets/get", Some("secret"), PATH),
        ("pets/get", Some("1"), "allowed"),
        ("not/described", None, UNDECIDED),
    ] {
        assert_eq!(check(&private, target, id, Some(&spec)), expected);
        assert_eq!(check(&private, target, id, None), UNDECIDED);
        assert_eq!(check(&public, target, id, Some(&spec)), "allowed");
        assert_eq!(check(&public, target, id, None), "allowed");
    }
    for (target, id, expected) in [
        ("post /pets", None, POST),
        ("GET /pets/{petId}", Some("secret"), PATH),
        ("GET /pets/{petId}", Some("1"), "allowed"),
        ("GET /pets/{+petId}", Some("secret/x"), PATH),
        ("GET /pets/secret", None, PATH),
        ("GET /not/described/{petId}", Some("1"), "allowed"),
        ("GET /pets/secret/{petId}", Some("1"), PATH),
    ] {
        for copy in [None, Some(&*spec)] {
            assert_eq!(check(&private, target, id, copy), expected, "{target}");
            assert_eq!(check(&public, target, id, copy), "allowed", "{target}");
        }
    }
    // The copy says that these are no calls, and nobody is asked about them; an
    // allowed one is for the fetched description to refuse.
    let refused = check(&private, "DELETE /pets/{petId}", None, Some(&spec));
    assert!(
        refused.starts_with("the cached API description refuses this call: ")
            && refused.contains("petId"),
        "{refused}"
    );
    assert_eq!(check(&private, "pets/get", None, Some(&spec)), "allowed");
}

/// The method that a header names is held to the policy before the secret is
/// read that fetches a private description.
#[test]
fn a_method_in_a_header_is_decided_before_the_fetch() {
    let private = api_with(
        "aws_profile = \"dev\"\nopenapi = \"https://api.example.com/spec.json\"\nopenapi_auth = true",
    );
    let gate = gate_of(Config::parse("").unwrap().agent.policy_for(None));
    for (method, allowed) in [("GET", true), ("DELETE", false)] {
        let mut by_option = options();
        by_option.headers = vec![format!("X-HTTP-Method-Override: {method}")];
        let by_param = [("X-HTTP-Method-Override".to_owned(), method.to_owned())];
        for (options, params) in [(&by_option, &[][..]), (&options(), &by_param)] {
            let input = TargetInput {
                target: "GET /pets",
                options,
                params,
                body: None,
            };
            let checked = check_before_fetch(&private, &input, None, false, &gate, None);
            assert_eq!(checked.is_ok(), allowed, "{method}");
        }
        // Beside an option that no request can be built from, nothing is read.
        by_option.headers.push("NoColon".into());
        let input = TargetInput {
            target: "GET /pets",
            options: &by_option,
            params: &[],
            body: None,
        };
        let refused = check_before_fetch(&private, &input, None, false, &gate, None);
        let refused = refused.unwrap_err();
        assert!(refused.is::<ApiError>(), "{method}: {refused}");
    }
}

#[test]
fn a_graphql_operation_is_a_post_of_the_endpoint_without_its_schema() {
    let graphql = api_with("aws_profile = \"dev\"\ngraphql = \"/graphql\"");
    assert_eq!(check(&graphql, "query.viewer", None, None), POST);
}

/// What is held to the policy before the fetch is what is sent without one.
#[test]
fn a_target_that_needs_no_description_is_foreseen_as_it_is_sent() {
    let api = api_with("");
    for (target, method, body) in [
        ("/pets", None, None),
        ("/pets", None, Some(b"{}".to_vec())),
        ("DELETE /pets/1", None, None),
        ("https://api.example.com/other?x=1", None, None),
        ("GET /pets", Some("PATCH"), None),
    ] {
        let mut options = options();
        options.method = method.map(str::to_owned);
        let input = TargetInput {
            target,
            options: &options,
            params: &[],
            body,
        };
        let sent = build_target_request(&api, &input, None).unwrap().request;
        let (foreseen, _) = foresee_request(&api, &input, None).unwrap().unwrap();
        assert_eq!((foreseen.method, foreseen.url), (sent.method, sent.url));
    }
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

/// The boundary is in the body that `-d` gives, and only `-H` can name it.
#[test]
fn a_multipart_body_without_a_boundary_is_refused() {
    let header = |value: &str| {
        let mut options = options();
        options.headers = vec![format!("Content-Type: {value}")];
        options
    };
    let operation = || {
        HttpRequest::new("post", "https://x/files")
            .with_header("Content-Type", "multipart/form-data")
            .with_body(b"--zz".to_vec())
    };
    let api = api_with("");
    for error in [
        apply_options(operation(), &api, &options()).unwrap_err(),
        build_request(
            &api,
            None,
            &header("multipart/mixed"),
            "/files",
            Some(vec![]),
        )
        .unwrap_err(),
    ] {
        assert!(
            matches!(error, ApiError::BoundaryRequired { .. }),
            "{error:?}"
        );
    }
    let named = header("multipart/form-data; boundary=zz");
    let request = apply_options(operation(), &api, &named).unwrap();
    assert_eq!(
        request.header("content-type"),
        Some("multipart/form-data; boundary=zz")
    );
}
