//! `kurama api <API> --ops [QUERY]`, `<OP> --describe`, `[OP] --schema`,
//! `--skill` and `--refresh-spec`: what prints the API's OpenAPI description.
//!
//! stdout carries the operation table, the description, their `--json`
//! forms, the `--schema` contract, or the `--skill` SKILL.md; warnings about what the description holds that kurama cannot
//! represent go to stderr.

use anyhow::Result;
use serde_json::Value;

use crate::adapters::config::{ApiDescription, ApiProfile, SpecSource};
use crate::console::progress;
use crate::domain::functions::api_request::diagnostic_origin;
use crate::domain::functions::api_schema::{SchemaContract, schema_document};
use crate::domain::functions::api_skill::{SkillAuth, SkillDescriptionSource, render_skill};
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::operation_lookup::search_operations;
use crate::domain::functions::spec_output::{
    operation_json, operations_json, render_operation_description, render_operations_table,
};
use crate::domain::types::RequestAuth;
use crate::domain::types::api_spec::{ApiSpec, Operation};
use crate::shell::api_error::ApiError;
use crate::shell::api_runtime::ApiRuntime;
use crate::shell::cli::commands::api_command::{ApiCommand, SpecReading, options_contract};
use crate::shell::cli::commands::api_target::find_target_operation;
use crate::shell::spec_loader::{
    LoadedSpec, SpecAccess, SpecOrigin, load_spec_verbose, load_spec_with,
};
use crate::stdout::print_json;

/// Warning lines printed before `... and N more`.
const WARNINGS_SHOWN: usize = 5;

/// `--refresh-spec`: fetch the description again and say what came back.
pub async fn refresh_spec(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    access: SpecAccess<'_>,
) -> Result<LoadedSpec> {
    let loaded = load_spec_with(runtime, api, true, "--refresh-spec", access).await?;
    progress!(
        "# {}: {} {} with {} operations, from {}",
        api.name,
        loaded.spec.title,
        loaded.spec.version,
        loaded.spec.operations.len(),
        loaded.origin
    );
    print_warnings(&loaded.spec);
    Ok(loaded)
}

/// What `command` reads off the description, on stdout. A TARGET is looked up
/// there and never called.
pub async fn print_reading(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    reading: &SpecReading,
) -> Result<()> {
    let name = shell_quote(&api.name);
    match (reading, command.target.as_deref()) {
        (SpecReading::Operations(query), _) => list_operations(runtime, api, command, query).await,
        (SpecReading::Description, Some(target)) => {
            describe_operation(runtime, api, command, target).await
        }
        (SpecReading::Description, None) => Err(ApiError::ArgumentInvalid(format!(
            "--describe is about one operation: run `kurama api {name} <OP> --describe` with one that `kurama api {name} --ops` lists"
        ))
        .into()),
        (SpecReading::Schema, target) => print_schema(runtime, api, command, target).await,
        (SpecReading::Skill, Some(_)) => Err(ApiError::ArgumentInvalid(format!(
            "--skill is about the whole API: run `kurama api {name} --skill`, or `kurama api {name} <OP> --schema` for the contract of one operation"
        ))
        .into()),
        (SpecReading::Skill, None) if !api.base_url.is_configured() => {
            Err(ApiError::ArgumentInvalid(
                "--skill writes a Skill that calls an [api.*] section; a description file has none"
                    .to_owned(),
            )
            .into())
        }
        (SpecReading::Skill, None) => print_skill(runtime, api, command).await,
    }
}

/// `--ops` and `--describe`: the table or description, or the JSON document.
fn print_listing(json: bool, text: String, document: Value) -> Result<()> {
    if json {
        return Ok(print_json(&document)?);
    }
    print!("{text}");
    Ok(())
}

/// `--ops [QUERY]`: the matching operations as a table or JSON.
async fn list_operations(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    query: &str,
) -> Result<()> {
    let loaded = load_description(runtime, api, command, "--ops").await?;
    print_warnings(&loaded.spec);
    let operations = search_operations(&loaded.spec, query);
    if operations.is_empty() {
        progress!("# no operation matches {query:?}");
    }
    print_listing(
        command.output.json,
        render_operations_table(&operations),
        operations_json(&operations),
    )
}

/// `<OP> --describe`: one operation, its inputs and the example command.
async fn describe_operation(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    target: &str,
) -> Result<()> {
    let loaded = load_description(runtime, api, command, "--describe").await?;
    let operation = find_target_operation(api, &loaded.spec, target, &command.request)?;
    print_listing(
        command.output.json,
        render_operation_description(api.argument(), operation),
        operation_json(api.argument(), operation),
    )
}

/// `[OP] --schema`: the contract of every operation, or of `target`, as
/// one JSON document (or the results of `--jq` on it). The description's
/// warnings are in the document, so stderr stays quiet.
async fn print_schema(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    target: Option<&str>,
) -> Result<()> {
    let loaded = load_description(runtime, api, command, "--schema").await?;
    let operations = match target {
        Some(target) => vec![find_target_operation(
            api,
            &loaded.spec,
            target,
            &command.request,
        )?],
        None => loaded.spec.operations.iter().collect(),
    };
    Ok(print_json(&contract_document(api, &loaded, &operations))?)
}

/// The description, for the option that `needed` it.
async fn load_description(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    command: &ApiCommand,
    needed: &str,
) -> Result<LoadedSpec> {
    let (refresh, verbose) = (command.spec.refresh, command.output.verbose);
    let access = SpecAccess::WithCredential;
    load_spec_verbose(runtime, api, refresh, needed, access, verbose).await
}

/// The `--schema` document of `operations`, which `--skill` renders too.
fn contract_document(api: &ApiProfile, loaded: &LoadedSpec, operations: &[&Operation]) -> Value {
    let contract = SchemaContract {
        api: api.argument(),
        base_url: api.base_url.resolve(Some(&loaded.spec)),
        spec: &loaded.spec,
        source: source_json(&loaded.origin),
        options: options_contract(),
    };
    schema_document(&contract, operations)
}

/// `--skill`: the SKILL.md of the API on stdout.
async fn print_skill(runtime: &ApiRuntime, api: &ApiProfile, command: &ApiCommand) -> Result<()> {
    let (refresh, verbose) = (command.spec.refresh, command.output.verbose);
    let access = SpecAccess::WithCredential;
    let skill = render_api_skill(runtime, api, refresh, access, verbose).await?;
    print!("{skill}");
    Ok(())
}

/// The SKILL.md of the API, rendered from the same contract `--schema`
/// prints. The description is loaded the way `--schema` loads it (with
/// `access`); the credential source is only named, never started.
pub async fn render_api_skill(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    refresh: bool,
    access: SpecAccess<'_>,
    verbose: bool,
) -> Result<String> {
    let loaded = load_spec_verbose(runtime, api, refresh, "--skill", access, verbose).await?;
    let source = runtime.auth_source(api)?;
    let auth = match (&api.aws_profile, &source) {
        (Some(aws_profile), _) => SkillAuth::SigV4 {
            aws_profile,
            service: api.signing.service.as_deref(),
            region: api.signing.region.as_deref(),
        },
        (None, None) => SkillAuth::None,
        (None, Some(RequestAuth::OAuth(client))) => SkillAuth::OAuth {
            source: &client.name,
        },
        (None, Some(RequestAuth::Token(token))) => SkillAuth::Token {
            source: &token.name,
            placement: &token.placement,
        },
    };
    let description_source = match &api.spec {
        Some(ApiDescription {
            source: SpecSource::Url(_),
            account,
            ..
        }) => SkillDescriptionSource::Url {
            with_credential: account.is_some(),
        },
        _ => SkillDescriptionSource::File,
    };
    let document = contract_document(
        api,
        &loaded,
        &loaded.spec.operations.iter().collect::<Vec<_>>(),
    );
    Ok(render_skill(&document, &auth, description_source))
}

/// Where the description came from, for the contract's `source`: of a URL the
/// origin, as the rest can be an access link.
pub(crate) fn source_json(origin: &SpecOrigin) -> serde_json::Value {
    use serde_json::json;
    match origin {
        SpecOrigin::File(path) => json!({"kind": "file", "path": path.display().to_string()}),
        SpecOrigin::Fetched { url } => json!({"kind": "fetched", "url": diagnostic_origin(url)}),
        SpecOrigin::Cached { url, fetched_at } => {
            json!({"kind": "cached", "url": diagnostic_origin(url), "fetched_at": fetched_at.to_rfc3339()})
        }
        SpecOrigin::Validated { url, fetched_at } => {
            json!({"kind": "validated", "url": diagnostic_origin(url), "fetched_at": fetched_at.to_rfc3339()})
        }
        SpecOrigin::Stale {
            url,
            fetched_at,
            reason,
        } => json!({
            "kind": "stale",
            "url": diagnostic_origin(url),
            "fetched_at": fetched_at.to_rfc3339(),
            "reason": reason,
        }),
        SpecOrigin::Unchecked { url, fetched_at } => {
            json!({"kind": "unchecked", "url": diagnostic_origin(url), "fetched_at": fetched_at.to_rfc3339()})
        }
    }
}

/// The description's warnings on stderr (held until the explorer exits).
pub fn print_warnings(spec: &ApiSpec) {
    for line in spec.warnings.iter().take(WARNINGS_SHOWN) {
        progress!("# warning: {line}");
    }
    if spec.warnings.len() > WARNINGS_SHOWN {
        progress!(
            "# warning: ... and {} more",
            spec.warnings.len() - WARNINGS_SHOWN
        );
    }
}
