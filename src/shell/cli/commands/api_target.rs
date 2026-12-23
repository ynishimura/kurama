//! The TARGET of `kurama api <API> <TARGET>`: whether it is an operation of
//! the API's description, the description it needs, and the request it makes
//! with `-X`, `-H`, `-P`, `-d` and `--select`.

use anyhow::Result;

use super::api_command::ApiRequestOptions;
use super::api_source::request_base_url;
use super::api_spec::{not_found, refresh_spec};
use crate::adapters::config::{ApiDescription, ApiProfile};
use crate::domain::functions::api_request::{
    TargetLocation, parse_target, resolve_url, with_default_headers, with_headers,
};
use crate::domain::functions::graphql_call::build_graphql_request;
use crate::domain::functions::operation_lookup::{
    OperationTarget, find_operation, parse_operation_target,
};
use crate::domain::functions::operation_request::build_operation_request;
use crate::domain::types::api_spec::{ApiSpec, SpecFormat};
use crate::ports::HttpRequest;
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
#[derive(Debug, Clone, Copy)]
pub struct SpecLoad {
    pub refresh: bool,
    pub access: SpecAccess,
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
    load: SpecLoad,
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

/// The request of the target, an operation looked up in `spec`: the `-P`
/// parameters checked and placed, the body attached; a GraphQL operation is
/// its query document with `--select` as the selection. A `METHOD /path` the
/// description does not know is a plain request when no `-P` was given.
pub fn build_target_request(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    spec: Option<&ApiSpec>,
) -> Result<TargetRequest, ApiError> {
    let (target, params, select) = (input.target, input.params, input.options.select.as_deref());
    let plain = || {
        let body = input.body.clone();
        Ok(TargetRequest {
            request: build_request(api, spec, input.options, target, body)?,
            route: None,
            graphql: false,
        })
    };
    let (TargetKind::Operation, Some(spec)) = (target_kind(api, target), spec) else {
        return plain();
    };
    let Some(operation) = find_operation(spec, target) else {
        let is_concrete_path = matches!(
            parse_operation_target(target),
            OperationTarget::MethodPath { path, .. } if !path.contains('{')
        );
        if is_concrete_path && params.is_empty() && select.is_none() {
            return plain();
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
    use crate::adapters::config::ApiToml;
    use crate::domain::types::ApiHeaders;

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
