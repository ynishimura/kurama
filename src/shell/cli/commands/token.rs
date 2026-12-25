//! `kurama token <PROFILE> [--json] [--fingerprint]`: the credential of an
//! `[auth.*]` source on stdout -- an OAuth access token, refreshed or newly
//! granted when needed, or the value a `kind = "token"` source's reference
//! names -- or, with `--fingerprint`, only its SHA-256. A `kind = "secrets"`
//! source has several values and no one credential, so it is refused.
//! The one command that prints an `[auth.*]` credential on stdout as a
//! document; `env` prints it only inside the export script a shell runs.

use crate::stdout::print_json;
use anyhow::Result;

use super::source::{CredentialSource, ensure_source_credential, resolve_or_connect};
use crate::adapters::config::Config;
use crate::domain::functions::export::{
    generate_fingerprint_json, generate_token_json, token_fingerprint,
};
use crate::domain::types::AuthKind;
use crate::shell::agent_policy::{check_printing, is_agent_run};
use crate::shell::api_runtime::ApiRuntimeOptions;
use crate::shell::cli::executor::CliExecutorError;

pub async fn handle_token_command(
    name: &str,
    json: bool,
    fingerprint: bool,
    verbose: bool,
    config: Config,
) -> Result<()> {
    let unsupported = |kind: &'static str| CliExecutorError::KindUnsupported {
        name: name.to_string(),
        kind,
        verb: "token",
    };
    let (source, config) = resolve_or_connect(config, name, true).await?;
    let source = match source {
        CredentialSource::Auth(source) => {
            if !fingerprint {
                check_printing(&source, "token", is_agent_run())?;
            }
            source
                .request_auth()
                .map_err(|_| unsupported(AuthKind::Secrets.as_str()))?
        }
        CredentialSource::Aws(_) => return Err(unsupported("aws").into()),
    };
    let options = ApiRuntimeOptions {
        report_secret_reads: verbose,
        ..ApiRuntimeOptions::default()
    };
    let credential = ensure_source_credential(config, &source, options).await?;
    match (fingerprint, json) {
        (true, true) => print_json(&generate_fingerprint_json(&credential))?,
        (true, false) => println!("{}", token_fingerprint(&credential)),
        (false, true) => print_json(&generate_token_json(&credential))?,
        (false, false) => println!("{}", credential.expose()),
    }
    Ok(())
}
