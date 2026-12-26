//! The TARGET of `kurama api <API> <TARGET>`: whether it is an operation of
//! the API's description, the description it needs, and the request it makes
//! with `-X`, `-H`, `-P`, `-d` and `--select`. With `--describe` or `--schema`
//! it is looked up only.

use anyhow::{Context, Result};

use super::api_command::{ApiPages, ApiRequestOptions};
use super::api_source::request_base_url;
use super::api_spec::refresh_spec;
use crate::adapters::config::{ApiDescription, ApiProfile};
use crate::domain::functions::agent_policy::method_headers;
use crate::domain::functions::api_request::{
    ApiTarget, TargetLocation, join_base_path, missing_boundary, parse_target, resolve_url,
    with_default_headers, with_headers,
};
use crate::domain::functions::approval_question::CallWords;
use crate::domain::functions::form_body::write_form_body;
use crate::domain::functions::graphql_call::build_graphql_request;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::operation_lookup::{
    OperationTarget, find_operation, parse_operation_target, suggest_operations,
};
use crate::domain::functions::operation_request::{
    build_operation_request, fill_path_parameter, place_values,
};
use crate::domain::types::RequestAuth;
use crate::domain::types::api_spec::{ApiSpec, Operation, SpecFormat};
use crate::domain::types::http::{is_method, mask_secret_headers_with};
use crate::ports::HttpRequest;
use crate::shell::agent_policy::{AgentPolicyDenied, check_api_request};
use crate::shell::api_error::{ApiError, RefusedByCopy, Unprinted};
use crate::shell::api_runtime::ApiRuntime;
use crate::shell::approval::ApiGate;
use crate::shell::spec_loader::{LoadedSpec, SpecAccess, load_spec_verbose};

/// Candidates named when an operation is not found.
const SUGGESTIONS: usize = 3;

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
    /// `query` or `mutation`, where the request calls a GraphQL operation,
    /// whose answer may carry `errors` with a 200.
    pub graphql: Option<String>,
}

impl TargetRequest {
    /// What a second call to see the answer of a failed one would be.
    pub fn unprinted(&self) -> Unprinted {
        let is_read = match &self.graphql {
            Some(root) => root == "query",
            None => matches!(self.request.method.as_str(), "GET" | "HEAD"),
        };
        if is_read {
            Unprinted::Read
        } else {
            Unprinted::Write
        }
    }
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
    Plain(ApiTarget),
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
            ) => TargetKind::Plain(parsed),
            (TargetLocation::Path(_), true, Some(_)) => TargetKind::Operation,
            _ => TargetKind::Plain(parsed),
        },
        Err(_) => TargetKind::Operation,
    }
}

/// Refuse a TARGET that no description can make right. One can have a path with
/// a `#`, as `GET /#Action=ListUsers`, and no value of a query with one.
pub fn check_target(target: &str) -> Result<(), ApiError> {
    let refused = match parse_target(target) {
        Ok(ApiTarget {
            location: TargetLocation::Path(location) | TargetLocation::Url(location),
            ..
        }) if location
            .split_once('?')
            .is_some_and(|(_, query)| query.contains('#')) =>
        {
            FRAGMENT
        }
        Err(_) if matches!(parse_operation_target(target), OperationTarget::Id(id) if id.contains("://")) => {
            "TARGET is a URL in another form than `https://host/path` or `GET https://host/path`"
        }
        _ => return Ok(()),
    };
    Err(ApiError::ArgumentInvalid(refused.to_owned()))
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
        TargetKind::Plain(_) if !input.params.is_empty() => {
            return Err(ApiError::ArgumentInvalid(
                "-P applies to an operation of the API description; TARGET is a plain request"
                    .to_owned(),
            )
            .into());
        }
        TargetKind::Plain(_) if input.options.select.is_some() => {
            return Err(select_needs_graphql(target).into());
        }
        TargetKind::Plain(_) if load.refresh => {
            return refresh_spec(runtime, api, load.access).await.map(Some);
        }
        // The file named is read even where `--base-url` makes it needless,
        // so that a mistyped path sends nothing.
        TargetKind::Plain(_) if !api.base_url.is_configured() => (false, target.to_owned()),
        TargetKind::Plain(_) => return Ok(None),
    };
    load_spec_verbose(runtime, api, refresh, &needed, load.access, load.verbose)
        .await
        .map(Some)
}

/// The operation of a TARGET that is read about and not called. A bare `/path`
/// names the one the same command calls without the option, which its method
/// says. A query belongs to the call, unless the description has it in a path.
pub fn find_target_operation<'a>(
    api: &ApiProfile,
    spec: &'a ApiSpec,
    target: &str,
    options: &ApiRequestOptions,
) -> Result<&'a Operation, ApiError> {
    let named = if target.starts_with('/') {
        let method = method_or_default(options.method.clone(), options.data.is_some());
        format!("{method} {target}")
    } else {
        target.to_owned()
    };
    let path = named.split('?').next().unwrap_or_default();
    find_operation(spec, &named)
        .or_else(|| find_operation(spec, path))
        .ok_or_else(|| match path.contains("://") {
            // Not repeated: a URL can be an access link.
            true => ApiError::ArgumentInvalid(format!(
                "TARGET is a URL, which names no operation; `kurama api {} --ops` lists them",
                shell_quote(&api.name)
            )),
            false => not_found(api, spec, path),
        })
}

fn not_found(api: &ApiProfile, spec: &ApiSpec, target: &str) -> ApiError {
    ApiError::OperationNotFound {
        api: api.name.clone(),
        target: target.to_string(),
        candidates: suggest_operations(spec, target, SUGGESTIONS)
            .iter()
            .map(|operation| operation.id.clone())
            .collect(),
    }
}

/// Hold an agent's target to the policy before its description is fetched with
/// the API's credential, so that a refused call reads no secret. A public one is
/// fetched first. A target that says its method and its path is decided by them,
/// and an operationId, which says neither, by the `copy`. Whether the input fits
/// is for the fetched description to say, and the request built from that is
/// checked again; but nobody is asked about one the copy has and refuses, unless
/// `refresh` says that the copy is old.
pub fn check_before_fetch(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    pages: Option<&ApiPages>,
    refresh: bool,
    gate: &ApiGate,
    copy: Option<&ApiSpec>,
) -> Result<()> {
    if !matches!(&api.spec, Some(spec) if spec.account.is_some()) {
        return Ok(());
    }
    let says_itself = foresee_request(api, input, None)?.is_some();
    let Some((request, route)) = foresee_request(api, input, copy)? else {
        return Err(ApiError::OperationUndecided {
            api: api.name.clone(),
        }
        .into());
    };
    if check_api_request(gate.policy(), &request).is_err() {
        if says_itself {
            check_paged_method(pages, &request)?;
        }
        if !refresh && copy.is_some_and(|spec| find_operation(spec, input.target).is_some()) {
            check_paged_method(pages, &request)
                .and_then(|()| build_target_request(api, input, copy).map(drop))
                .with_context(|| RefusedByCopy(api.name.clone()))?;
        }
    }
    match check_request(&request, route, gate) {
        Err(denied) if !says_itself => Err(ApiError::CachedOperationDenied {
            api: api.name.clone(),
            denied,
        }
        .into()),
        checked => Ok(checked?),
    }
}

/// `--pages` repeats the request.
pub fn check_paged_method(pages: Option<&ApiPages>, request: &HttpRequest) -> Result<(), ApiError> {
    if pages.is_none() || request.method == "GET" {
        return Ok(());
    }
    Err(ApiError::ArgumentInvalid(format!(
        "--pages sends the request once per page, so it takes a GET only; this request is {}",
        request.method
    )))
}

/// Hold a request to the policy, once the audit log has what it is.
pub fn check_request(
    request: &HttpRequest,
    route: Option<&str>,
    gate: &ApiGate,
) -> Result<(), AgentPolicyDenied> {
    crate::shell::audit::note_request(&request.method, route);
    gate.check(request)
}

/// The words of the command that a person is shown beside the request, without
/// the value of a header that carries a credential, as the one of the API's `source`.
pub fn call_words(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    pages: Option<&ApiPages>,
    source: Option<&RequestAuth>,
) -> CallWords {
    let credential = match (&api.aws_profile, source) {
        (Some(profile), _) => format!(" (AWS profile {})", shell_quote(profile)),
        (None, Some(source)) => format!(" (token of {})", shell_quote(source.name())),
        (None, None) => String::new(),
    };
    let key_header = source.and_then(RequestAuth::header_name);
    let is_operation = matches!(target_kind(api, input.target), TargetKind::Operation);
    let masked = |given: &[String], sign: &str, shown_sign: &str| -> Vec<String> {
        let pairs: Vec<(String, String)> = given
            .iter()
            .map(|pair| pair.split_once(sign).unwrap_or((pair, "")))
            .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
            .collect();
        let also: Vec<&str> = key_header.into_iter().collect();
        mask_secret_headers_with(&pairs, &also)
            .into_iter()
            .map(|(name, value)| format!("{name}{shown_sign}{value}"))
            .collect()
    };
    CallWords {
        // A name with a space or a bracket in it is quoted, so it is no credential.
        api: format!("{}{credential}", shell_quote(&api.name)),
        operation: is_operation.then(|| input.target.to_owned()),
        params: masked(&input.options.params, "=", "="),
        headers: masked(&input.options.headers, ":", ": "),
        select: input.options.select.clone(),
        body: input.body.clone(),
        pages: pages.map(|pages| pages.limit),
    }
}

/// The method, the URL and the headers the target comes to, with the path
/// template when the `copy` has the operation: as the copy says, else as the
/// target says itself. `None` for an operationId the copy does not have.
fn foresee_request<'a>(
    api: &ApiProfile,
    input: &TargetInput<'_>,
    copy: Option<&'a ApiSpec>,
) -> Result<Option<(HttpRequest, Option<&'a str>)>, ApiError> {
    let Ok(base_url) = request_base_url(api, None) else {
        return Ok(None);
    };
    let format = api.spec.as_ref().map(|spec| &spec.format);
    let mut route = None;
    let mut headers = Vec::new();
    let (method, url) = match (target_kind(api, input.target), format) {
        (TargetKind::Plain(target), _) => {
            let url = match target.location {
                TargetLocation::Path(path) => join_base_path(&base_url, &path),
                TargetLocation::Url(url) => url,
            };
            (method_or_default(target.method, input.body.is_some()), url)
        }
        (TargetKind::Operation, Some(SpecFormat::GraphQl(endpoint))) => {
            ("POST".to_owned(), join_base_path(&base_url, &endpoint.path))
        }
        (TargetKind::Operation, _) => {
            let operation = copy.and_then(|spec| find_operation(spec, input.target));
            let (method, template) = match (operation, parse_operation_target(input.target)) {
                (Some(operation), _) => (operation.method.clone(), operation.path.clone()),
                (None, OperationTarget::MethodPath { method, path }) => (method, path),
                (None, OperationTarget::Id(_)) => return Ok(None),
            };
            route = operation.map(|operation| operation.path.as_str());
            let path = input.params.iter().fold(template, |path, (name, value)| {
                fill_path_parameter(&path, name, value)
            });
            // Each may be a header, which only the description says.
            headers.extend(input.params.iter().cloned());
            (method, join_base_path(&base_url, &path))
        }
    };
    let method = input.options.method.clone().unwrap_or(method);
    let mut request = HttpRequest::new(method, url);
    request.headers = headers;
    Ok(Some((apply_options(request, api, input.options)?, route)))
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
            graphql: None,
        })
    };
    let (TargetKind::Operation, Some(spec)) = (target_kind(api, target), spec) else {
        return plain();
    };
    let Some(operation) = find_operation(spec, target) else {
        // The query of a call may have JSON.
        let is_concrete_path = matches!(
            parse_operation_target(target),
            OperationTarget::MethodPath { path, .. } if !path.split('?').next().unwrap_or_default().contains('{')
        );
        if is_concrete_path && params.is_empty() && select.is_none() {
            return plain();
        }
        return Err(not_found(api, spec, target));
    };
    let base_url = request_base_url(api, Some(spec))?;
    let body = input.body.clone();
    let refuse = |error| ApiError::OperationInput {
        api: api.name.clone(),
        base_url: api.argument().base_url.map(String::from),
        error,
    };
    let request = match (&operation.graphql, select) {
        (Some(field), select) => {
            build_graphql_request(&base_url, operation, field, params, body, select)
        }
        (None, Some(_)) => return Err(select_needs_graphql(target)),
        (None, None) => place_values(operation, params)
            .and_then(|values| build_operation_request(&base_url, operation, &values, body)),
    }
    .map_err(refuse)?;
    let request = apply_options(request, api, input.options)?;
    Ok(TargetRequest {
        request: write_form_body(request, operation).map_err(refuse)?,
        route: operation.graphql.is_none().then(|| operation.path.clone()),
        graphql: operation.graphql.as_ref().map(|field| field.root.clone()),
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
    let (TargetLocation::Path(location) | TargetLocation::Url(location)) = &target.location;
    if location.contains('#') {
        return Err(ApiError::ArgumentInvalid(FRAGMENT.to_owned()));
    }
    let base_url = request_base_url(api, spec)?;
    let url = resolve_url(&base_url, &target.location).map_err(ApiError::ArgumentInvalid)?;
    let method = method_or_default(target.method, body.is_some());
    let mut request = HttpRequest::new(method, url);
    if let Some(body) = body {
        request = request.with_body(body);
    }
    apply_options(request, api, options)
}

/// The method a plain target names; a body makes the default one POST.
fn method_or_default(method: Option<String>, has_body: bool) -> String {
    method.unwrap_or_else(|| if has_body { "POST" } else { "GET" }.to_owned())
}

/// `-X`, `-H`, the API's `headers` and the defaults on a request: the
/// method option wins, `headers` replace the ones of the same name, `-H`
/// replaces both, `Accept` defaults to JSON and so does `Content-Type` when
/// there is a body. A `multipart/*` one has to name its boundary. A `Host`
/// beside a credential is the configuration's to name, as it can decide who is
/// given the request.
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
    let names_host = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"));
    if names_host && (api.auth.is_some() || api.aws_profile.is_some()) {
        return Err(ApiError::ArgumentInvalid(format!(
            "a Host header beside a credential can only be set in headers of [api.{}]",
            api.name
        )));
    }
    let request = with_headers(with_headers(request, api.headers.iter()), headers);
    let methods = method_headers(&request).map(|(_, method)| method);
    if let Some(wrong) = methods
        .chain([request.method.as_str()])
        .find(|name| !is_method(name))
    {
        return Err(ApiError::ArgumentInvalid(format!(
            "{wrong:?} is no HTTP method"
        )));
    }
    match missing_boundary(&request) {
        Some(media_type) => Err(ApiError::BoundaryRequired { media_type }),
        None => Ok(with_default_headers(request)),
    }
}

const FRAGMENT: &str =
    "TARGET has a `#`, and what follows it is never sent; write %23 for one in a value";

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
#[path = "api_target_tests.rs"]
mod tests;
