//! `kurama api <API> [TARGET] [OPTIONS]`: one HTTP request to an `[api.*]`
//! profile with its source's bearer token, or with a SigV4 signature from
//! its `aws_profile`'s role credentials.
//!
//! TARGET is a path, a URL, `METHOD /path`, or an operation of the API's
//! OpenAPI description (`api_spec`); without one, the explorer opens on a
//! terminal. stdout carries the response body, the `--jq` results, or the
//! `--include` envelope `{status, headers, body}` -- or nothing, when
//! `--output PATH` takes a 2xx body; everything else goes to stderr. A status
//! outside 2xx is `API_HTTP_ERROR` (exit 4); with `--json` or `--include` the
//! answer is still printed first, so nobody has to repeat the call to see it. A
//! GraphQL operation answered with `errors` is `API_GRAPHQL_ERROR` (exit 4)
//! the same way, whatever the status.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

use super::api_command::{
    ApiCommand, ApiConnectionOptions, ApiOutputOptions, ApiPages, ApiSpecOptions,
};
use super::api_pages::{dry_run_note, fetch_pages};
use super::api_plan::{AwsProfile, DryRunPlan};
use super::api_source::{check_sender, decide_for_agent, resolve_api};
use super::api_spec::{
    describe_operation, list_operations, print_schema, print_skill, refresh_spec,
};
use super::api_target::{
    SpecLoad, TargetInput, TargetRequest, build_target_request, check_before_fetch, check_request,
    load_target_description, parse_params,
};
use super::connect_first::connect_first;
use crate::adapters::config::{ApiProfile, Config};
use crate::adapters::jq::{JqFailed, filter_json};
use crate::adapters::output_file::OutputFile;
use crate::console::progress;
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::api_body_fit::fit_body;
use crate::domain::functions::api_request::{
    body_as_json, indent_json, json_text, parse_target, render_dry_run, response_envelope,
};
use crate::domain::functions::graphql_call::has_graphql_errors;
use crate::domain::functions::signing_target::SigningHint;
use crate::domain::types::SecretRef;
use crate::domain::types::api_spec::ApiSpec;
use crate::domain::types::request_history::HistoryEntry;
use crate::ports::sts::StsError;
use crate::ports::{HttpRequest, HttpResponse};
use crate::shell::agent_policy::{AgentDecision, api_policy, is_agent_run};
use crate::shell::api_error::ApiError;
use crate::shell::api_runtime::{ApiCredential, ApiRuntime, ApiRuntimeOptions, answered_status};
use crate::shell::executor::ExecutorError;
use crate::shell::spec_loader::{SpecAccess, SpecOrigin};
use crate::shell::tui::explorer::handle_explorer_command;
use crate::shell::tui::terminal::stdout_is_interactive;
use crate::stdout::{print_json, print_lines, write_bytes};

pub async fn handle_api_command(command: ApiCommand, config: Config) -> Result<()> {
    let (api, config) = match select_api(&command, &config) {
        Err(unknown @ ApiError::NotFound(_)) => {
            let goes_on = command.goes_to_the_api();
            let check = |config: &Config| Ok(check_arguments(&command, config)?);
            let config = connect_first(&command.api, goes_on, check, unknown.into()).await?;
            (select_api(&command, &config)?, config)
        }
        api => (api?, config),
    };
    let params = parse_params(&command.request.params)?;
    // A dry run says what an agent's run is told, whoever asks for it.
    let policy = match command.output.dry_run {
        true => api_policy(&config, &api.name, true, false),
        false => api_policy(&config, &api.name, is_agent_run(), command.request.confirm),
    };
    let runtime = create_runtime(config, &command.connection, command.output.verbose)?;
    let json = command.output.json;
    if let Some(query) = &command.spec.ops {
        return list_operations(
            &runtime,
            &api,
            query,
            json,
            command.spec.refresh,
            command.output.verbose,
        )
        .await;
    }
    if let Some(target) = &command.spec.describe {
        return describe_operation(
            &runtime,
            &api,
            target,
            json,
            command.spec.refresh,
            command.output.verbose,
        )
        .await;
    }
    if let Some(target) = &command.spec.schema {
        return print_schema(
            &runtime,
            &api,
            target.as_deref(),
            command.spec.refresh,
            command.output.verbose,
        )
        .await;
    }
    if command.spec.skill {
        if !api.base_url.is_configured() {
            return Err(ApiError::ArgumentInvalid(
                "--skill writes a Skill that calls an [api.*] section; a description file has none"
                    .to_owned(),
            )
            .into());
        }
        return print_skill(&runtime, &api, command.spec.refresh, command.output.verbose).await;
    }
    let Some(target) = command.target.as_deref() else {
        return handle_missing_target(&command.spec, api, runtime, command.output.verbose).await;
    };
    execute_target(&runtime, &api, &command, target, &params, policy.as_ref()).await
}

/// The API of the command in `config`, with the options over its section.
fn select_api(command: &ApiCommand, config: &Config) -> Result<ApiProfile, ApiError> {
    let api = resolve_api(config, &command.api, command.base_url.as_deref())?;
    let mut api = apply_signing_options(api, &command.signing)?;
    if let Some(max_bytes) = command.connection.max_bytes {
        api.max_response_bytes = Some(max_bytes);
    }
    // Stop before even loading an operation description over unverified TLS.
    if command.connection.insecure && (api.auth.is_some() || api.aws_profile.is_some()) {
        return Err(ApiError::ArgumentInvalid(
            "remove --insecure when sending credentials".into(),
        ));
    }
    Ok(api)
}

/// What the run refuses before it reads a description or a credential, for a
/// person who is still to be asked for the one of `config`.
fn check_arguments(command: &ApiCommand, config: &Config) -> Result<(), ApiError> {
    let api = select_api(command, config)?;
    let params = parse_params(&command.request.params)?;
    let Some(target) = command.target.as_deref() else {
        return Ok(());
    };
    command.output.check_output()?;
    if let Some(path) = &command.output.output {
        check_output_path(path)?;
    }
    let input = TargetInput {
        target,
        options: &command.request,
        params: &params,
        body: find_body(command.request.data.as_deref())?,
    };
    // An operationId needs the description.
    if parse_target(target).is_ok() {
        build_target_request(&api, &input, None)?;
    }
    Ok(())
}

fn create_runtime(
    config: Config,
    options: &ApiConnectionOptions,
    verbose: bool,
) -> Result<ApiRuntime> {
    ApiRuntime::from_config(
        Arc::new(config),
        ApiRuntimeOptions {
            untried_key: None,
            timeout: Duration::from_secs(options.timeout_secs),
            accept_invalid_certs: options.insecure,
            open_browser: true,
            report_secret_reads: verbose,
        },
    )
}

async fn handle_missing_target(
    spec: &ApiSpecOptions,
    api: ApiProfile,
    runtime: ApiRuntime,
    verbose: bool,
) -> Result<()> {
    if spec.refresh {
        refresh_spec(&runtime, &api, SpecAccess::WithCredential).await?;
        return Ok(());
    }
    // An agent or a pipe must get an answer instead of a blank TUI.
    if !crate::shell::tui::terminal::supports_tui() {
        return Err(ApiError::TargetRequired.into());
    }
    handle_explorer_command(api, runtime, verbose, None).await
}

/// The explorer the home screen's palette opens: `kurama api <API>` on a
/// terminal, with the form of `start` open once the description is loaded.
pub async fn handle_explorer_at(name: &str, start: HistoryEntry, config: Config) -> Result<()> {
    let matches =
        crate::shell::cli::build_command().try_get_matches_from(["kurama", "api", name])?;
    let crate::shell::cli::command::CliCommand::Api(command) =
        crate::shell::cli::parser::parse_cli_command(&matches)
    else {
        unreachable!("`kurama api <API>` parses as the api command");
    };
    let api = resolve_api(&config, &command.api, None)?;
    let api = apply_signing_options(api, &command.signing)?;
    let runtime = create_runtime(config, &command.connection, command.output.verbose)?;
    handle_explorer_command(api, runtime, command.output.verbose, Some(start)).await
}

async fn execute_target(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    target: &str,
    params: &[(String, String)],
    policy: Option<&AgentPolicy>,
) -> Result<()> {
    let (request_options, output_options, spec_options) =
        (&command.request, &command.output, &command.spec);
    let pages = command.pages.as_ref();
    output_options.check_output()?;
    if !output_options.dry_run {
        check_sender(api, is_agent_run())?;
    }
    if let Some(path) = &output_options.output {
        check_output_path(path)?;
    }
    let input = TargetInput {
        target,
        options: request_options,
        params,
        body: read_body(request_options.data.as_deref())?,
    };
    let check = |copy: Option<&ApiSpec>| check_before_fetch(api, &input, policy, copy);
    let access = match policy {
        // A dry run sends nothing with the API's credential, the description
        // fetch included.
        _ if output_options.dry_run => SpecAccess::WithoutCredential,
        Some(_) => SpecAccess::Checked(&check),
        None => SpecAccess::WithCredential,
    };
    let load = SpecLoad {
        refresh: spec_options.refresh,
        access,
        verbose: output_options.verbose,
    };
    let loaded = load_target_description(runtime, api, &input, load).await?;
    let spec = loaded.as_ref().map(|loaded| &*loaded.spec);
    let call = build_target_request(api, &input, spec)?;
    if pages.is_some() && call.request.method != "GET" {
        return Err(ApiError::ArgumentInvalid(format!(
            "--pages sends the request once per page, so it takes a GET only; this request is {}",
            call.request.method
        ))
        .into());
    }
    if output_options.dry_run {
        let body_file = request_options
            .data
            .as_deref()
            .and_then(|data| data.strip_prefix('@'))
            .filter(|path| *path != "-");
        let plan = PlanInput {
            description: loaded.as_ref().map(|loaded| &loaded.origin),
            refresh: spec_options.refresh,
            body_file,
            pages,
            agent: decide_for_agent(api, policy, &call.request),
        };
        return match output_options.plan_requested() {
            true => print_plan(runtime, api, output_options, plan, call.request).await,
            false => describe_run(runtime, api, output_options, plan, call.request).await,
        };
    }
    // Before the request's credential is read: a refused call reaches nothing.
    check_request(&call.request, call.route.as_deref(), policy)?;
    match pages {
        Some(pages) => fetch_pages(runtime, api, output_options, pages, policy, call).await,
        None => execute_request(runtime, api, output_options, call).await,
    }
}

/// What the target path knows about a plan besides the request.
struct PlanInput<'a> {
    description: Option<&'a SpecOrigin>,
    refresh: bool,
    body_file: Option<&'a str>,
    pages: Option<&'a ApiPages>,
    agent: AgentDecision,
}

/// The request on stderr, its credentials masked: also in the header a
/// `kind = "token"` source names, which no fixed list knows.
fn report_request(request: &HttpRequest, credential: &ApiCredential) {
    for line in render_dry_run(request, &credential.extra_secret_headers()) {
        progress!("{line}");
    }
}

/// `--dry-run` for a person: the request on stderr, and what its run would do.
async fn describe_run(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    options: &ApiOutputOptions,
    input: PlanInput<'_>,
    request: HttpRequest,
) -> Result<()> {
    let credential = runtime.credential(api, &request).await?;
    find_aws_profile(runtime, &credential).await?;
    let shown = ApiRuntime::preview(&credential, request)?;
    progress!("# dry run: nothing is sent");
    report_request(&shown, &credential);
    if let Some(path) = &options.output {
        progress!("# a 2xx body would be written to {}", path.display());
    }
    if let Some(pages) = input.pages {
        progress!("{}", dry_run_note(pages));
    }
    match input.agent {
        AgentDecision::Allowed => progress!("# the [agent] rules let an agent's run send this"),
        AgentDecision::NeedsConfirm(reason) => {
            progress!("# an agent's run needs --confirm: {reason}")
        }
        AgentDecision::Refused(reason) => progress!("# refused in an agent's run: {reason}"),
    }
    Ok(())
}

/// `--dry-run --json`: the plan document on stdout (or the `--jq` results
/// on it). The preview holds placeholder credentials only; `-v` adds the
/// human dry run on stderr.
async fn print_plan(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    options: &ApiOutputOptions,
    input: PlanInput<'_>,
    request: HttpRequest,
) -> Result<()> {
    let credential = runtime.credential(api, &request).await?;
    let aws_profile = find_aws_profile(runtime, &credential).await?;
    let shown = ApiRuntime::preview(&credential, request)?;
    if options.verbose {
        progress!("# dry run: nothing is sent");
        report_request(&shown, &credential);
    }
    let document = DryRunPlan {
        api: &api.name,
        request: &shown,
        credential: &credential,
        aws_profile,
        description: input.description,
        refresh: input.refresh,
        body_file: input.body_file,
        output: options.output.as_deref(),
        pages: input.pages,
        agent: &input.agent,
    }
    .to_json();
    Ok(print_json(&document)?)
}

/// The AWS profile the credential comes from, and where the keys are that sign
/// for it. What stops every run stops the dry run too: not for a client secret,
/// as the OAuth token may be in the store.
async fn find_aws_profile(
    runtime: &ApiRuntime,
    credential: &ApiCredential,
) -> Result<Option<AwsProfile>> {
    let is_oauth = matches!(credential, ApiCredential::OAuth(_));
    let profile = match (credential, reference_aws_profile(credential)) {
        (ApiCredential::SigV4 { profile, .. }, _) => profile.clone(),
        (_, Some(name)) => match runtime.load_aws_profile(name).await {
            Err(_) if is_oauth => return Ok(None),
            profile => profile?,
        },
        (_, None) => return Ok(None),
    };
    let keys = runtime.find_signing_keys(&profile).await;
    match keys.lack_for(&profile) {
        None => Ok(Some((profile, keys))),
        Some(_) if is_oauth => Ok(None),
        Some(lack) => Err(ExecutorError::from(StsError::KeysLacking(lack)).into()),
    }
}

/// The AWS profile an `aws-*://` reference of the credential is read with.
fn reference_aws_profile(credential: &ApiCredential) -> Option<&str> {
    let secret = match credential {
        ApiCredential::OAuth(client) => client.client_secret.as_ref()?,
        ApiCredential::Token(source) => &source.token,
        ApiCredential::None | ApiCredential::SigV4 { .. } => return None,
    };
    match secret {
        SecretRef::Aws(reference) => Some(&reference.aws_profile),
        SecretRef::OnePassword(_) | SecretRef::Keychain(_) => None,
    }
}

async fn execute_request(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    options: &ApiOutputOptions,
    call: TargetRequest,
) -> Result<()> {
    let unprinted = (options.jq.is_some() || !options.json).then(|| call.unprinted());
    let (mut request, graphql) = (call.request, call.graphql.is_some());
    // Whether a GraphQL operation failed is in the body, so that one is read
    // before it is saved.
    request.save_to = options.output.clone().filter(|_| !graphql);
    let response = send_request(runtime, api, options.verbose, request).await?;
    // A GraphQL server answers a failed operation with 200 and `errors`.
    let failure = if !response.is_success() {
        let failure = runtime.http_error(api, &response).with_unprinted(unprinted);
        Some(match call.route {
            Some(_) => failure,
            None => failure.of_typed_path(api),
        })
    } else if graphql {
        has_graphql_errors(&response.body).then_some(ApiError::GraphQl { unprinted })
    } else {
        None
    };
    if let Some(failure) = failure {
        if options.prints_failure() {
            // Why the call failed is the error, also where a filter fits none.
            let _ = write_output(&fitted(&response, options), options);
        }
        return Err(failure.into());
    }
    match &options.output {
        Some(path) if graphql => save_body(path, &response.body)
            .map_err(|source| ApiError::output_failed(path, Some(response.status), source).into()),
        Some(_) => Ok(()),
        None => write_output(&fitted(&response, options), options),
    }
}

/// Send one request, with a metadata-only summary in verbose mode.
pub(crate) async fn send_request(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    verbose: bool,
    request: HttpRequest,
) -> Result<HttpResponse> {
    if verbose {
        let credential = runtime.credential(api, &request).await?;
        let shown = ApiRuntime::preview(&credential, request.clone())?;
        report_request(&shown, &credential);
    }
    let answer = runtime.call(api, request).await;
    if let Some(status) = answered_status(&answer) {
        crate::shell::audit::note_status(status);
        if verbose {
            progress!("< HTTP {status}");
        }
    }
    let response = answer?;
    if verbose {
        progress!("< {} headers", response.headers.len());
    }
    Ok(response)
}

/// `--service` / `--region` over the profile's `service` / `region`. They
/// belong to an `aws_profile` API; on any other they are a mistake.
fn apply_signing_options(
    mut api: ApiProfile,
    options: &SigningHint,
) -> Result<ApiProfile, ApiError> {
    if *options == SigningHint::default() {
        return Ok(api);
    }
    if api.aws_profile.is_none() {
        let name = match api.base_url.is_configured() {
            true => format!("[api.{}]", api.name),
            false => api.name,
        };
        return Err(ApiError::ArgumentInvalid(format!(
            "--service and --region apply to an API with aws_profile; {name} has none"
        )));
    }
    api.signing = options.clone().or(api.signing);
    Ok(api)
}

/// `-d`: `@-` reads stdin, `@path` reads a file, anything else is literal.
fn read_body(data: Option<&str>) -> Result<Option<Vec<u8>>, ApiError> {
    let Some(data) = data else {
        return Ok(None);
    };
    match data.strip_prefix('@') {
        Some("-") => {
            let mut body = Vec::new();
            std::io::stdin()
                .read_to_end(&mut body)
                .map_err(|error| ApiError::ArgumentInvalid(format!("-d @-: {error}")))?;
            Ok(Some(body))
        }
        Some(path) => std::fs::read(path)
            .map(Some)
            .map_err(|error| ApiError::ArgumentInvalid(format!("-d @{path}: {error}"))),
        None => Ok(Some(data.as_bytes().to_vec())),
    }
}

/// `read_body` for a check before the call: a file is only looked for, as it can
/// be a pipe, which has its bytes once.
fn find_body(data: Option<&str>) -> Result<Option<Vec<u8>>, ApiError> {
    match data.and_then(|data| data.strip_prefix('@')) {
        Some("-") => Ok(Some(Vec::new())),
        Some(path) => std::fs::metadata(path)
            .map(|_| Some(Vec::new()))
            .map_err(|error| ApiError::ArgumentInvalid(format!("-d @{path}: {error}"))),
        None => read_body(data),
    }
}

/// A PATH `--output` must not replace, refused before the request: a
/// read-only file (someone protected it, and a rename would not ask) or a
/// directory.
fn check_output_path(path: &Path) -> Result<(), ApiError> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => Err(ApiError::output_failed(
            path,
            None,
            std::io::ErrorKind::IsADirectory.into(),
        )),
        Ok(metadata) if metadata.permissions().readonly() => Err(ApiError::output_failed(
            path,
            None,
            std::io::ErrorKind::PermissionDenied.into(),
        )),
        _ => Ok(()),
    }
}

fn save_body(path: &Path, body: &[u8]) -> std::io::Result<()> {
    let mut file = OutputFile::create(path.to_owned())?;
    file.write(body)?;
    file.keep()
}

/// The body, the `--jq` results, or the `--include` envelope on stdout.
///
/// A person reading a body on a terminal gets it as text, JSON laid out, with
/// a final newline; a pipe or a file gets the server's bytes exactly, which
/// `--json` ends with a newline, and `--include` and `--jq` one line per
/// document.
pub(super) fn write_output(response: &HttpResponse, options: &ApiOutputOptions) -> Result<()> {
    if let Some(lines) = result_lines(response, options)? {
        print_lines(lines);
        return Ok(());
    }
    if !stdout_is_interactive() {
        write_bytes(&response.body);
        if options.json && !response.body.ends_with(b"\n") {
            // A line, as of every command: what follows is stderr's.
            write_bytes(b"\n");
        }
        return Ok(());
    }
    let body = indent_json(&response.body)
        .unwrap_or_else(|| String::from_utf8_lossy(&response.body).into_owned());
    let ended = body.is_empty() || body.ends_with('\n');
    print!("{body}{}", if ended { "" } else { "\n" });
    Ok(())
}

/// The response as printed: with `--shape` / `--sample`, its body cut to
/// fit; the headers, the status and the bytes `--output` writes are the
/// server's.
pub(super) fn fitted(response: &HttpResponse, options: &ApiOutputOptions) -> HttpResponse {
    let mut shown = response.clone();
    if let Some(fit) = options.fit {
        shown.body = fit_body(&response.body, fit);
    }
    shown
}

/// The `--include` envelope or the `--jq` results, one line each, or with
/// `--json` the text of a body that is not JSON as a string; `None` when the
/// body itself is the output.
fn result_lines(
    response: &HttpResponse,
    options: &ApiOutputOptions,
) -> Result<Option<Vec<String>>, JqFailed> {
    let envelope = options
        .include
        .then(|| response_envelope(response).to_string());
    let Some(filter) = options.jq.as_deref() else {
        let text = || serde_json::Value::from(String::from_utf8_lossy(&response.body)).to_string();
        let is_text = options.json && json_text(&response.body).is_none();
        return Ok(envelope
            .or_else(|| is_text.then(text))
            .map(|text| vec![text]));
    };
    let text = match &envelope {
        Some(text) => text.as_bytes(),
        // As in jq. A write that worked is no error for want of an answer.
        None if response.body.trim_ascii().is_empty() => return Ok(Some(Vec::new())),
        // Parsed as well as filtered: this one refuses a body nested so deep
        // that the reader of the filter would take the whole stack.
        None if body_as_json(&response.body).is_some() => &response.body,
        None => {
            return Err(JqFailed(
                "the response body is not JSON; drop --jq, or filter the text in `body` of --include".into(),
            ));
        }
    };
    filter_json(filter, text).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::ApiHeaders;
    use crate::domain::types::base_url::BaseUrl;

    fn api() -> ApiProfile {
        ApiProfile {
            name: "svc".into(),
            description: None,
            base_url: BaseUrl::Configured("https://api.example.com/v1/".into()),
            auth: Some("svc".into()),
            aws_profile: None,
            signing: SigningHint::default(),
            spec: None,
            headers: ApiHeaders::default(),
            max_response_bytes: None,
        }
    }

    fn aws_api(service: Option<&str>, region: Option<&str>) -> ApiProfile {
        ApiProfile {
            name: "apigw".into(),
            description: None,
            base_url: BaseUrl::Configured("https://api.example.com".into()),
            auth: None,
            aws_profile: Some("dev".into()),
            signing: SigningHint {
                service: service.map(str::to_string),
                region: region.map(str::to_string),
            },
            spec: None,
            headers: ApiHeaders::default(),
            max_response_bytes: None,
        }
    }

    #[test]
    fn service_and_region_options_win_over_the_profile_and_need_aws_profile() {
        let with_region = SigningHint {
            region: Some("us-east-1".into()),
            ..SigningHint::default()
        };
        let overridden = apply_signing_options(
            aws_api(Some("execute-api"), Some("ap-northeast-1")),
            &with_region,
        )
        .unwrap();
        assert_eq!(
            overridden.signing,
            SigningHint {
                service: Some("execute-api".into()),
                region: Some("us-east-1".into()),
            }
        );
        assert_eq!(
            apply_signing_options(aws_api(None, None), &SigningHint::default())
                .unwrap()
                .signing,
            SigningHint::default()
        );
        assert_eq!(
            apply_signing_options(api(), &SigningHint::default()).unwrap(),
            api()
        );
        assert!(matches!(
            apply_signing_options(api(), &with_region).unwrap_err(),
            ApiError::ArgumentInvalid(message) if message.contains("[api.svc] has none")
        ));
    }

    #[test]
    fn body_sources() {
        assert_eq!(read_body(None).unwrap(), None);
        assert_eq!(read_body(Some("{}")).unwrap(), Some(b"{}".to_vec()));
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"from-file").unwrap();
        assert_eq!(
            read_body(Some(&format!("@{}", file.path().display()))).unwrap(),
            Some(b"from-file".to_vec())
        );
        assert!(matches!(
            read_body(Some("@/nonexistent/body.json")).unwrap_err(),
            ApiError::ArgumentInvalid(_)
        ));
    }

    #[test]
    fn a_read_only_file_or_a_directory_at_the_path_is_refused_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("kept.json");
        std::fs::write(&file, b"kept").unwrap();
        check_output_path(&file).unwrap();
        check_output_path(&directory.path().join("new.json")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(matches!(
            check_output_path(&file).unwrap_err(),
            ApiError::OutputFailed { source, .. } if source.kind() == std::io::ErrorKind::PermissionDenied
        ));
        assert!(matches!(
            check_output_path(directory.path()).unwrap_err(),
            ApiError::OutputFailed { source, .. } if source.kind() == std::io::ErrorKind::IsADirectory
        ));
        assert_eq!(std::fs::read(&file).unwrap(), b"kept");
    }

    /// `None` is the body as the server wrote it.
    #[test]
    fn json_is_the_body_and_a_filter_finds_nothing_in_an_empty_one() {
        let lines = |body: &str, json: bool, jq: Option<&str>| {
            let options = ApiOutputOptions {
                jq: jq.map(str::to_owned),
                json,
                include: false,
                dry_run: false,
                verbose: false,
                output: None,
                fit: None,
            };
            let response = HttpResponse {
                status: 200,
                headers: vec![],
                body: body.into(),
            };
            result_lines(&response, &options).unwrap()
        };
        assert_eq!(lines("{\"n\":1e999,\"m\":10.00}", true, None), None);
        assert_eq!(lines("ok", true, None).unwrap(), ["\"ok\""]);
        assert_eq!(lines(" \n", true, Some(".id")).unwrap(), [""; 0]);
    }

    /// The reader of the filter follows the nesting with the stack.
    #[test]
    fn a_body_nested_without_end_is_refused_before_the_filter_reads_it() {
        let options = ApiOutputOptions {
            jq: Some("length".into()),
            json: false,
            include: false,
            dry_run: false,
            verbose: false,
            output: None,
            fit: None,
        };
        let answer = |body: String| {
            let response = HttpResponse {
                status: 200,
                headers: vec![],
                body: body.into_bytes(),
            };
            result_lines(&response, &options).map(Option::unwrap)
        };
        let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
        assert_eq!(answer(nested(100)).unwrap(), ["1"]);
        let error = answer(nested(100_000)).unwrap_err();
        assert!(error.to_string().contains("is not JSON"), "{error}");
    }

    #[test]
    fn output_path_is_refused_beside_what_prints_the_body_except_in_a_dry_run() {
        let options = |include: bool, jq: Option<&str>, dry_run: bool, output: Option<&str>| {
            ApiOutputOptions {
                jq: jq.map(str::to_string),
                // Errors are JSON; the body goes to the file all the same.
                json: true,
                include,
                dry_run,
                verbose: false,
                output: output.map(std::path::PathBuf::from),
                fit: None,
            }
            .check_output()
            .is_ok()
        };
        assert!(options(false, None, false, Some("/tmp/x")));
        assert!(!options(true, None, false, Some("/tmp/x")));
        assert!(!options(false, Some("."), false, Some("/tmp/x")));
        assert!(options(true, Some("."), true, Some("/tmp/x")));
        assert!(options(true, Some("."), false, None));
    }
}
