//! `kurama status --ready [--json]`: whether each AWS profile, `[auth.*]`, `[api.*]` and `[db.*]` can be used right now, from the reads `status` makes.
//!
//! It reads the AWS files, `config.toml`, the session cache and the token
//! store, as `status` does, and never calls STS, a token endpoint, an API or
//! 1Password, nor resolves a secret: whether one could be read is judged from
//! its reference, which is never printed.

use anyhow::Result;
use serde::Serialize;

use super::source::check_name_collisions;
use super::status::{first_step, gather_auth_statuses, gather_profile_statuses};
use crate::adapters::config::{Config, db::DbAuth, db::DbConnection};
use crate::adapters::profile::{listed_profiles, load_profiles, named_profiles};
use crate::adapters::program_path::find_program;
use crate::adapters::token_store::create_token_store;
use crate::console::progress;
use crate::domain::functions::source_readiness::{
    OnePassword, Readiness, SourceReadiness, auth_readiness, aws_readiness, dependent_readiness,
    named, secret_condition,
};
use crate::domain::types::{CellValue, DbUser};
use crate::shell::cli::client::tab_separated;
use crate::stdout::print_json;

/// The environment variable the 1Password CLI reads a service account from.
const SERVICE_ACCOUNT_VAR: &str = "OP_SERVICE_ACCOUNT_TOKEN";

#[derive(Serialize)]
struct ReadyOutput {
    schema_version: u8,
    kind: &'static str,
    /// Every source is `ready`, and something is configured.
    ready: bool,
    /// What to do first, where nothing is configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    sources: Vec<SourceReadiness>,
}

pub async fn run(json: bool, config: &Config) -> Result<()> {
    let rows = readiness_rows(config).await?;
    let hint = first_step(rows.is_empty(), config);
    let output = ReadyOutput {
        schema_version: 1,
        kind: "status_ready",
        ready: hint.is_none() && rows.iter().all(|row| row.state == Readiness::Ready),
        hint,
        sources: rows,
    };
    if json {
        print_json(&output)?;
    } else {
        print!("{}", render_table(&output.sources));
        if let Some(hint) = output.hint {
            progress!("# Nothing to list: {hint}");
        }
    }
    Ok(())
}

/// One row per AWS profile, `[auth.*]`, `[api.*]` and `[db.*]`, from the
/// reads `status` makes; `preset setup` reads its API's row from here too.
pub(super) async fn readiness_rows(config: &Config) -> Result<Vec<SourceReadiness>> {
    let profiles = load_profiles()?;
    let listed = listed_profiles(&profiles, config);
    check_name_collisions(&listed, config)?;
    let sources = config.auth_sources();
    let apis = config.api_profiles();
    let now = crate::adapters::clock::now();
    let has_account = std::env::var(SERVICE_ACCOUNT_VAR).is_ok_and(|v| !v.is_empty())
        || config.onepassword.service_account_keychain.is_some();
    let one_password = &match &config.onepassword.cli_path {
        path if find_program(path).is_none() => OnePassword::NoCli(path.clone()),
        _ if has_account => OnePassword::Headless,
        _ => OnePassword::Prompts,
    };

    // What names a profile may name one that is not listed.
    let mut profiles = named_profiles(&profiles);
    profiles.sort_by(|a, b| a.name().cmp(b.name()));
    let aws_rows: Vec<SourceReadiness> = gather_profile_statuses(&profiles, config, now)
        .await
        .iter()
        .map(|status| aws_readiness(status, one_password, now))
        .collect();
    let aws = |name: &str| named(&aws_rows, "aws", name);
    let mut rows = aws_rows.clone();
    rows.retain(|row| listed.iter().any(|profile| profile.name() == row.name));
    let statuses = gather_auth_statuses(&sources, create_token_store().as_ref(), now).await;
    for source in &sources {
        let status = &statuses[source.name()];
        rows.push(auth_readiness(source, status, one_password, &aws, now));
    }
    let known = rows.clone();
    for api in &apis {
        let needs = [
            api.auth.as_deref().map(|name| named(&known, "auth", name)),
            api.aws_profile.as_deref().map(aws),
        ];
        rows.push(dependent_readiness(
            &api.name,
            "api",
            needs.into_iter().flatten().collect(),
            "the API is called without a credential",
        ));
    }
    for (name, connection) in config.db_connections() {
        let needs = match connection {
            DbConnection::Server(server) => {
                let mut needs = match &server.username {
                    DbUser::Named(_) => vec![],
                    DbUser::Kept(reference) => {
                        vec![secret_condition(reference, one_password, &aws)]
                    }
                };
                needs.push(match &server.auth {
                    DbAuth::Password(password) => secret_condition(password, one_password, &aws),
                    DbAuth::Iam(iam) => aws(&iam.aws_profile),
                });
                needs.extend(server.tunnel.iter().map(|tunnel| aws(&tunnel.aws_profile)));
                needs
            }
            DbConnection::Sqlite(_) => vec![],
        };
        rows.push(dependent_readiness(
            name,
            "db",
            needs,
            "a local file, opened without a credential",
        ));
    }
    Ok(rows)
}

fn render_table(rows: &[SourceReadiness]) -> String {
    let cells: Vec<Vec<CellValue>> = rows
        .iter()
        .map(|row| {
            vec![
                row.kind.into(),
                row.name.clone().into(),
                serde_json::to_value(row.state)
                    .expect("a state serializes")
                    .into(),
                row.reason.clone().into(),
                row.next_actions.join("; ").into(),
            ]
        })
        .collect();
    tab_separated(
        ["kind", "name", "state", "reason", "next_actions"].into_iter(),
        &cells,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_table_names_the_state_and_what_to_run() {
        let row = SourceReadiness {
            name: "gh".into(),
            kind: "auth",
            state: Readiness::NeedsHuman,
            reason: "no token is stored".into(),
            expires_at: None,
            next_actions: vec!["kurama login gh".into()],
        };
        assert_eq!(
            render_table(&[row]),
            "kind\tname\tstate\treason\tnext_actions\nauth\tgh\tneeds_human\tno token is stored\tkurama login gh\n"
        );
    }
}
