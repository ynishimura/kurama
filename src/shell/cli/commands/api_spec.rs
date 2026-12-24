//! `kurama api <API> --ops [QUERY]`, `--describe <OP>`, `--schema [OP]`,
//! `--skill` and `--refresh-spec`: what prints the API's OpenAPI description.
//!
//! stdout carries the operation table, the description, their `--json`
//! forms, the `--schema` contract, or the `--skill` SKILL.md; warnings about what the description holds that kurama cannot
//! represent go to stderr.

use std::io::Write;

use anyhow::Result;
use serde_json::Value;

use crate::adapters::config::{ApiDescription, ApiProfile, SpecSource};
use crate::adapters::jq::apply_filter;
use crate::console::progress;
use crate::domain::functions::api_schema::{SchemaContract, schema_document};
use crate::domain::functions::api_skill::{SkillAuth, SkillDescriptionSource, render_skill};
use crate::domain::functions::operation_lookup::{
    find_operation, search_operations, suggest_operations,
};
use crate::domain::functions::spec_output::{
    operation_json, operations_json, render_operation_description, render_operations_table,
};
use crate::domain::types::RequestAuth;
use crate::domain::types::api_spec::{ApiSpec, Operation};
use crate::shell::api_error::ApiError;
use crate::shell::api_runtime::ApiRuntime;
use crate::shell::cli::commands::api_command::options_contract;
use crate::shell::spec_loader::{
    LoadedSpec, SpecAccess, SpecOrigin, load_spec_verbose, load_spec_with,
};

/// Candidates named when an operation is not found.
const SUGGESTIONS: usize = 3;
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

/// How `--ops` and `--describe` print: the table or description, the JSON
/// document, or the results of a jq filter on that document.
#[derive(Debug, Clone, Copy)]
pub struct ListingFormat<'a> {
    pub json: bool,
    pub jq: Option<&'a str>,
}

impl ListingFormat<'_> {
    fn write(self, text: String, document: serde_json::Value) -> Result<()> {
        let mut stdout = std::io::stdout().lock();
        match self.jq {
            Some(filter) => {
                for line in apply_filter(filter, &document, None).map_err(ApiError::Jq)? {
                    writeln!(stdout, "{line}")?;
                }
            }
            None if self.json => writeln!(stdout, "{document}")?,
            None => write!(stdout, "{text}")?,
        }
        Ok(())
    }
}

/// `--ops [QUERY]`: the matching operations as a table or JSON.
pub async fn list_operations(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    query: &str,
    format: ListingFormat<'_>,
    refresh: bool,
    verbose: bool,
) -> Result<()> {
    let loaded = load_spec_verbose(
        runtime,
        api,
        refresh,
        "--ops",
        SpecAccess::WithCredential,
        verbose,
    )
    .await?;
    print_warnings(&loaded.spec);
    let operations = search_operations(&loaded.spec, query);
    if operations.is_empty() {
        progress!("# no operation matches {query:?}");
    }
    format.write(
        render_operations_table(&operations),
        operations_json(&operations),
    )
}

/// `--describe <OP>`: one operation, its inputs and the example command.
pub async fn describe_operation(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    target: &str,
    format: ListingFormat<'_>,
    refresh: bool,
    verbose: bool,
) -> Result<()> {
    let loaded = load_spec_verbose(
        runtime,
        api,
        refresh,
        "--describe",
        SpecAccess::WithCredential,
        verbose,
    )
    .await?;
    let operation =
        find_operation(&loaded.spec, target).ok_or_else(|| not_found(api, &loaded.spec, target))?;
    format.write(
        render_operation_description(api.argument(), operation),
        operation_json(api.argument(), operation),
    )
}

/// `--schema [OP]`: the contract of every operation, or of `target`, as
/// one JSON document (or the results of `--jq` on it). The description's
/// warnings are in the document, so stderr stays quiet.
pub async fn print_schema(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    target: Option<&str>,
    jq: Option<&str>,
    refresh: bool,
    verbose: bool,
) -> Result<()> {
    let loaded = load_spec_verbose(
        runtime,
        api,
        refresh,
        "--schema",
        SpecAccess::WithCredential,
        verbose,
    )
    .await?;
    let operations = match target {
        Some(target) => vec![
            find_operation(&loaded.spec, target)
                .ok_or_else(|| not_found(api, &loaded.spec, target))?,
        ],
        None => loaded.spec.operations.iter().collect(),
    };
    ListingFormat { json: true, jq }
        .write(String::new(), contract_document(api, &loaded, &operations))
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
pub async fn print_skill(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    refresh: bool,
    verbose: bool,
) -> Result<()> {
    let skill =
        render_api_skill(runtime, api, refresh, SpecAccess::WithCredential, verbose).await?;
    write!(std::io::stdout().lock(), "{skill}")?;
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

/// Where the description came from, for the contract's `source`.
pub(crate) fn source_json(origin: &SpecOrigin) -> serde_json::Value {
    use serde_json::json;
    match origin {
        SpecOrigin::File(path) => json!({"kind": "file", "path": path.display().to_string()}),
        SpecOrigin::Fetched { url } => json!({"kind": "fetched", "url": url}),
        SpecOrigin::Cached { url, fetched_at } => {
            json!({"kind": "cached", "url": url, "fetched_at": fetched_at.to_rfc3339()})
        }
        SpecOrigin::Validated { url, fetched_at } => {
            json!({"kind": "validated", "url": url, "fetched_at": fetched_at.to_rfc3339()})
        }
        SpecOrigin::Stale {
            url,
            fetched_at,
            reason,
        } => json!({
            "kind": "stale",
            "url": url,
            "fetched_at": fetched_at.to_rfc3339(),
            "reason": reason,
        }),
        SpecOrigin::Unchecked { url, fetched_at } => {
            json!({"kind": "unchecked", "url": url, "fetched_at": fetched_at.to_rfc3339()})
        }
    }
}

pub fn not_found(api: &ApiProfile, spec: &ApiSpec, target: &str) -> ApiError {
    ApiError::OperationNotFound {
        api: api.name.clone(),
        target: target.to_string(),
        candidates: suggest_operations(spec, target, SUGGESTIONS)
            .iter()
            .map(|operation| operation.id.clone())
            .collect(),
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
