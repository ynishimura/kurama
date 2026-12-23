//! `kurama status --ready [--json]`: whether each AWS profile, `[auth.*]`, `[api.*]` and `[db.*]` can be used right now, from the reads `status` makes.
//!
//! It reads the AWS files, `config.toml`, the session cache and the token
//! store, as `status` does, and never calls STS, a token endpoint, an API or
//! 1Password, nor resolves a secret: whether one could be read is judged from
//! its reference, which is never printed.

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::source::check_name_collisions;
use super::status::{FIRST_STEP, gather_auth_statuses, gather_profile_statuses};
use crate::adapters::config::{Config, OnePasswordConfig, db::DbAuth, db::DbConnection};
use crate::adapters::profile::{list_profiles, named_profiles};
use crate::adapters::token_store::create_token_store;
use crate::console::progress;
use crate::domain::Profile;
use crate::domain::functions::source_readiness::{
    OnePassword, Readiness, SigningKeys, SourceReadiness, auth_readiness, aws_readiness,
    dependent_readiness, named, require_keys, secret_condition,
};
use crate::shell::cli::client::{json_line, tab_separated};

/// The environment variable the 1Password CLI reads a service account from.
const SERVICE_ACCOUNT_VAR: &str = "OP_SERVICE_ACCOUNT_TOKEN";

/// By which the AWS SDK gets the keys of a container's role, where no profile
/// has any.
const CONTAINER_KEYS_VARS: [&str; 3] = [
    "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI",
    "AWS_CONTAINER_CREDENTIALS_FULL_URI",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
];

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
    // A workspace and a bucket have no row here.
    let nothing = rows.is_empty() && config.data.is_empty() && config.s3.is_empty();
    let output = ReadyOutput {
        schema_version: 1,
        kind: "status_ready",
        ready: !nothing && rows.iter().all(|row| row.state == Readiness::Ready),
        hint: nothing.then_some(FIRST_STEP),
        sources: rows,
    };
    if json {
        println!("{}", json_line(&output));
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
    let mut profiles = list_profiles(&config.onepassword)?;
    check_name_collisions(&profiles, config)?;
    profiles.sort_by(|a, b| a.name().cmp(b.name()));
    let sources = config.auth_sources();
    let apis = config.api_profiles();
    let now = crate::adapters::clock::now();
    let one_password = OnePassword {
        mfa_enabled: config.onepassword.enabled,
        headless: std::env::var(SERVICE_ACCOUNT_VAR).is_ok_and(|v| !v.is_empty())
            || config.onepassword.service_account_keychain.is_some(),
    };

    // What names a profile may name one that is not listed.
    let named_profiles = named_profiles(&profiles);
    let aws_rows: Vec<SourceReadiness> = gather_profile_statuses(&named_profiles, config, now)
        .await
        .iter()
        .zip(&named_profiles)
        .map(|(status, profile)| {
            let row = aws_readiness(status, one_password, now);
            let keys = signing_keys(profile, &named_profiles, &config.onepassword);
            require_keys(row, &status.session, keys, one_password)
        })
        .collect();
    let aws = |name: &str| named(&aws_rows, "aws", name);
    let mut rows = aws_rows.clone();
    rows.retain(|row| profiles.iter().any(|profile| profile.name() == row.name));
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
                let mut needs = vec![secret_condition(&server.username, one_password, &aws)];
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

/// Where the keys are that sign for `profile`, as `StsService::from_config`
/// chooses them. Nothing is read to tell: an item is there, a process or an
/// SSO session answers, as far as the settings say.
fn signing_keys<'a>(
    profile: &'a Profile,
    profiles: &[Profile],
    onepassword: &OnePasswordConfig,
) -> SigningKeys<'a> {
    if onepassword.enabled && onepassword.get_item_for_key(profile.name()).is_some() {
        return SigningKeys::OnePassword;
    }
    let signer = match profile.source_profile() {
        Some(source) => source,
        None if profile.can_assume_role() && !profile.has_keys() && !onepassword.enabled => {
            "default"
        }
        None => profile.name(),
    };
    // Where the signer names a source_profile in its turn, the SDK follows it.
    let has_keys = profiles
        .iter()
        .any(|p| p.name() == signer && (p.has_keys() || p.source_profile().is_some()));
    let in_container = || {
        CONTAINER_KEYS_VARS
            .iter()
            .any(|v| std::env::var_os(v).is_some())
    };
    if has_keys || in_container() {
        SigningKeys::Sdk
    } else {
        SigningKeys::Missing(signer)
    }
}

fn render_table(rows: &[SourceReadiness]) -> String {
    let cells: Vec<Vec<Value>> = rows
        .iter()
        .map(|row| {
            vec![
                row.kind.into(),
                row.name.clone().into(),
                serde_json::to_value(row.state).expect("a state serializes"),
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
    use crate::adapters::profile::parser::parse_aws_profiles;

    #[test]
    fn the_keys_are_those_of_the_profile_that_signs() {
        const CONFIG: &str = "[profile user]\naws_access_key_id = a\n\
             [profile bare]\nregion = us-east-1\n\
             [profile role]\nrole_arn = arn\nsource_profile = user\n\
             [profile chained]\nrole_arn = arn\nsource_profile = role\n\
             [profile keyless]\nrole_arn = arn\nsource_profile = bare\n\
             [profile gone]\nrole_arn = arn\nsource_profile = nowhere\n\
             [profile token]\nrole_arn = arn\nweb_identity_token_file = /token\n\
             [profile alone]\nrole_arn = arn\n";
        let profiles: Vec<Profile> =
            parse_aws_profiles(CONFIG, "[default]\naws_access_key_id = b\n")
                .into_values()
                .collect();
        let off = OnePasswordConfig {
            enabled: false,
            ..Default::default()
        };
        let mapped = OnePasswordConfig {
            enabled: true,
            mappings: [("bare".to_owned(), "item".to_owned())].into(),
            ..Default::default()
        };
        for (name, without, with) in [
            ("user", SigningKeys::Sdk, SigningKeys::Sdk),
            (
                "bare",
                SigningKeys::Missing("bare"),
                SigningKeys::OnePassword,
            ),
            ("role", SigningKeys::Sdk, SigningKeys::Sdk),
            ("chained", SigningKeys::Sdk, SigningKeys::Sdk),
            (
                "keyless",
                SigningKeys::Missing("bare"),
                SigningKeys::Missing("bare"),
            ),
            (
                "gone",
                SigningKeys::Missing("nowhere"),
                SigningKeys::Missing("nowhere"),
            ),
            ("token", SigningKeys::Sdk, SigningKeys::Sdk),
            // Without 1Password the SDK starts at `default`; with it, at the
            // profile, whose role has no source.
            ("alone", SigningKeys::Sdk, SigningKeys::Missing("alone")),
        ] {
            let profile = profiles.iter().find(|p| p.name() == name).unwrap();
            assert_eq!(signing_keys(profile, &profiles, &off), without, "{name}");
            assert_eq!(signing_keys(profile, &profiles, &mapped), with, "{name}");
        }
    }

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
