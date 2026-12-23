//! The TARGET of `kurama api <API> <TARGET>`: whether it is an operation of
//! the API's description, the description it needs, and the request it makes
//! with `-X`, `-H`, `-P`, `-d` and `--select`.

use anyhow::Result;

use super::api_command::ApiRequestOptions;
use super::api_source::request_base_url;
use super::api_spec::{not_found, refresh_spec};
use crate::adapters::config::{ApiDescription, ApiProfile};
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::api_request::{
    TargetLocation, parse_target, resolve_url, with_default_headers, with_headers,
};
use crate::domain::functions::graphql_call::build_graphql_request;
use crate::domain::functions::operation_lookup::{
    OperationTarget, find_operation, parse_operation_target,
};
use crate::domain::functions::operation_request::{build_operation_request, fill_path_parameter};
use crate::domain::types::api_spec::{ApiSpec, SpecFormat};
use crate::ports::HttpRequest;
use crate::shell::agent_policy::{AgentPolicyDenied, check_api_request};
use crate::shell::api_error::ApiError;
use crate::shell::api_runtime::ApiRuntime;
use crate::shell::spec_loader::{LoadedSpec, SpecAccess, load_spec_verbose};

/// A TARGET with the options that make it a request.
pub struct TargetInput<'a> {
    pub target: &'a str,
    pub options: &'a ApiRequestOptions,
    /// `-P`, parsed.
    pub params: &'a [(String, String)],
    /// `-d`, read.
    pub body: Option<Vec<u8>>,
}

/// What a TARGET sends.
pub struct TargetRequest {
    pub request: HttpRequest,
    /// The path template of the operation called, for the audit log.
    pub route: Option<String>,
    /// Whether the request calls a GraphQL operation, whose answer may
    /// carry `errors` with a 200.
    pub graphql: bool,
}

/// How a target loads the description: `--refresh-spec`, whether it may use
/// the API's credential, and `-v`.
#[derive(Clone, Copy)]
pub struct SpecLoad<'a> {
    pub refresh: bool,
    pub access: SpecAccess<'a>,
    pub verbose: bool,
}

/// How a TARGET is answered.
enum TargetKind {
    /// `/path`, a URL, or `METHOD /path` without a description: the request
    /// is built from the arguments alone.
    Plain,
    /// The description decides: an operationId, or `METHOD /path` that the
    /// description knows.
    Operation,
}

/// Whether `target` needs the description. A `METHOD /path` is looked up
/// in the description when the API has one, so `-P` parameters can fill
/// its template; a `/path` or a URL never is.
fn target_kind(api: &ApiProfile, target: &str) -> TargetKind {
    match parse_target(target) {
        Ok(parsed) => match (&parsed.location, parsed.method.is_some(), &api.spec) {
            // Every GraphQL operation is `POST <endpoint>`: that target is
            // the endpoint itself, sent as it is.
            (
                TargetLocation::Path(_),
                true,
                Some(ApiDescription {
                    format: SpecFormat::GraphQl(_),
                    ..
                }),
            ) => TargetKind::Plain,
            (TargetLocation::Path(_), true, Some(_)) => TargetKind::Operation,
            _ => TargetKind::Plain,
        },
        Err(_) => TargetKind::Operation,
    }
}

/// The description the target needs: an operation is looked up in it, and a
/// plain request takes it for `--refresh-spec` or for the server URL of a
/// description file. Options that do not go with the target are refused
/// before it is fetched.
pub async fn load_target_description(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    input: &TargetInput<'_>,
    load: SpecLoad<'_>,
) -> Result<Option<LoadedSpec>> {
    let target = input.target;
    let (refresh, needed) = match target_kind(api, target) {
        TargetKind::Operation if api.spec.is_none() => {
            return Err(ApiError::ArgumentInvalid(format!(
                "TARGET must be a path starting with '/', an http(s) URL, or `METHOD /path`; an operationId needs openapi under [api.{}]; got {target:?}",
                api.name
            ))
            .into());
        }
        TargetKind::Operation => (load.refresh, format!("the target {target:?}")),
        TargetKind::Plain if !input.params.is_empty() => {
            return Err(ApiError::ArgumentInvalid(
                "-P applies to an operation of the API description; TARGET is a plain request"
                    .to_owned(),
            )
            .into());
        }
        TargetKind::Plain if input.options.select.is_some() => {
            return Err(select_needs_graphql(target).into());
        }
        TargetKind::Plain if load.refresh => {
            return refresh_spec(runtime, api, load.access).await.map(Some);
        }
        // The file named is read even where `--base-url` makes it needless,
        // so that a mistyped path sends nothing.
        TargetKind::Plain if !api.base_url.is_configured() => (false, target.to_owned()),
        TargetKind::Plain => return Ok(None),
    };
    load_spec_verbose(runtime, api, refresh, &needed, load.access, load.verbose)
        .await
        .map(Some)
}

/// Hold an agent's target to the policy before its description is fetched,
/// going by the `copy` on disk or by what the target says itself: a refused
/// call reads no secret and sends nothing. The request built from the fetched
/// description is checked again.
pub fn check_before_fetch(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    policy: Option<&AgentPolicy>,
    copy: Option<&ApiSpec>,
) -> Result<()> {
    let is_public = api.spec.as_ref().is_none_or(|spec| spec.account.is_none());
    match build_target_request(api, input, copy) {
        Ok(call) => Ok(check_target_request(&call, policy)?),
        // Fetching a public description takes no credential, and it tells.
        Err(_) if is_public => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Hold a call to the policy, once the audit log has what it is.
pub fn check_target_request(
    call: &TargetRequest,
    policy: Option<&AgentPolicy>,
) -> Result<(), AgentPolicyDenied> {
    crate::shell::audit::note_request(&call.request.method, call.route.as_deref());
    check_api_request(policy, &call.request)
}

/// The request of the target, an operation looked up in `spec`: the `-P`
/// parameters checked and placed, the body attached; a GraphQL operation is
/// its query document with `--select` as the selection. A `METHOD /path` the
/// description does not know is a plain request when no `-P` was given.
/// Without a `spec` an operation is the method and the path its target says.
pub fn build_target_request(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    spec: Option<&ApiSpec>,
) -> Result<TargetRequest, ApiError> {
    let (target, params, select) = (input.target, input.params, input.options.select.as_deref());
    let send = |target: &str| {
        let body = input.body.clone();
        Ok(TargetRequest {
            request: build_request(api, spec, input.options, target, body)?,
            route: None,
            graphql: false,
        })
    };
    let spec = match (target_kind(api, target), spec) {
        (TargetKind::Plain, _) => return send(target),
        (TargetKind::Operation, None) => return send(&read_method_and_path(api, input)?),
        (TargetKind::Operation, Some(spec)) => spec,
    };
    let Some(operation) = find_operation(spec, target) else {
        let is_concrete_path = matches!(
            parse_operation_target(target),
            OperationTarget::MethodPath { path, .. } if !path.contains('{')
        );
        if is_concrete_path && params.is_empty() && select.is_none() {
            return send(target);
        }
        return Err(not_found(api, spec, target));
    };
    let base_url = request_base_url(api, Some(spec))?;
    let body = input.body.clone();
    let request = match (&operation.graphql, select) {
        (Some(field), select) => {
            build_graphql_request(&base_url, operation, field, params, body, select)
        }
        (None, Some(_)) => return Err(select_needs_graphql(target)),
        (None, None) => build_operation_request(&base_url, operation, params, body),
    }
    .map_err(|error| ApiError::OperationInput {
        api: api.name.clone(),
        error,
    })?;
    Ok(TargetRequest {
        request: apply_options(request, api, input.options)?,
        route: operation.graphql.is_none().then(|| operation.path.clone()),
        graphql: operation.graphql.is_some(),
    })
}

/// The `METHOD /path` an operation target says without the description: its
/// own with the `-P` values in the template, and the endpoint's on GraphQL.
fn read_method_and_path(api: &ApiProfile, input: &TargetInput<'_>) -> Result<String, ApiError> {
    if let Some(SpecFormat::GraphQl(endpoint)) = api.spec.as_ref().map(|spec| &spec.format) {
        return Ok(format!("POST {}", endpoint.path));
    }
    match parse_operation_target(input.target) {
        OperationTarget::MethodPath { method, path } => {
            let path = input.params.iter().fold(path, |path, (name, value)| {
                fill_path_parameter(&path, name, value)
            });
            Ok(format!("{method} {path}"))
        }
        OperationTarget::Id(_) => Err(ApiError::OperationUndecided {
            api: api.name.clone(),
        }),
    }
}

/// The request from the profile, the TARGET and the options; `-X` wins over
/// a method in the TARGET, and a body makes the default method POST.
/// `spec` is the description, when it was read.
fn build_request(
    api: &ApiProfile,
    spec: Option<&ApiSpec>,
    options: &ApiRequestOptions,
    target: &str,
    body: Option<Vec<u8>>,
) -> Result<HttpRequest, ApiError> {
    let target = parse_target(target).map_err(ApiError::ArgumentInvalid)?;
    let base_url = request_base_url(api, spec)?;
    let url = resolve_url(&base_url, &target.location).map_err(ApiError::ArgumentInvalid)?;
    let method = target
        .method
        .unwrap_or_else(|| if body.is_some() { "POST" } else { "GET" }.to_string());
    let mut request = HttpRequest::new(method, url);
    if let Some(body) = body {
        request = request.with_body(body);
    }
    apply_options(request, api, options)
}

/// `-X`, `-H`, the API's `headers` and the defaults on a request: the
/// method option wins, `headers` replace the ones of the same name, `-H`
/// replaces both, `Accept` defaults to JSON and so does `Content-Type` when
/// there is a body.
fn apply_options(
    mut request: HttpRequest,
    api: &ApiProfile,
    options: &ApiRequestOptions,
) -> Result<HttpRequest, ApiError> {
    if let Some(method) = options.method.as_deref() {
        request.method = method.to_ascii_uppercase();
    } else {
        request.method = request.method.to_ascii_uppercase();
    }
    let headers = options
        .headers
        .iter()
        .map(|header| {
            let (name, value) = header
                .split_once(':')
                .ok_or_else(|| ApiError::ArgumentInvalid("header must be `Name: value`".into()))?;
            Ok((name.trim(), value.trim()))
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let request = with_headers(with_headers(request, api.headers.iter()), headers);
    Ok(with_default_headers(request))
}

/// `--select` on a target that is not a GraphQL operation.
fn select_needs_graphql(target: &str) -> ApiError {
    ApiError::ArgumentInvalid(format!(
        "--select applies to a GraphQL operation (query.<field> or mutation.<field>); TARGET {target:?} is not one"
    ))
}

/// `-P name=value` pairs as given.
pub fn parse_params(params: &[String]) -> Result<Vec<(String, String)>, ApiError> {
    params
        .iter()
        .map(|param| {
            param
                .split_once('=')
                .filter(|(name, _)| !name.is_empty())
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .ok_or_else(|| {
                    ApiError::ArgumentInvalid(format!("-P {param:?} is not `name=value`"))
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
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
        let request =
            build_request(&api_with(""), None, &explicit, "DELETE /items/1", None).unwrap();
        assert_eq!(request.method, "PATCH");
        let request =
            build_request(&api_with(""), None, &options(), "DELETE /items/1", None).unwrap();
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
}
