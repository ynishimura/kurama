//! The checks between config.toml and the AWS profiles that `Config::parse` cannot make: an `[auth.*]` name that is also an AWS profile, a key that names a profile there is none of, and an `[agent.step_functions]` that does not fit its profile.
//!
//! `kurama config check` reports them. The config writer refuses a candidate
//! that has one of the first two, and `kurama diagnose` checks the last.

use std::path::PathBuf;

use anyhow::Result;
use serde_json::Value;

use super::Config;
use super::saved::NAMED;
use crate::adapters::error::CoreError;
use crate::adapters::profile::loader::AwsConfigLoader;
use crate::adapters::profile::{find_profile, listed_profiles, load_profiles};
use crate::domain::Profile;
use crate::domain::functions::step_functions::{Denied, Policy};
use crate::domain::types::SecretRef;

/// The section that lets an execution be diagnosed.
pub const DIAGNOSIS: &str = "agent.step_functions";

/// What the AWS files say about the names a configuration uses.
#[derive(Debug)]
pub struct AwsCheck {
    /// `[auth.*]` sections named like an AWS profile, as `auth.<name>`.
    pub collisions: Vec<(String, CoreError)>,
    /// The references that name no profile; `None` when the AWS config does
    /// not exist and they were not checked.
    pub unknown: Option<Vec<AwsReference>>,
    /// The AWS config file read (`AWS_CONFIG_FILE`, else `~/.aws/config`).
    pub aws_config: PathBuf,
}

/// Read the AWS profiles and check `config` against them. Without an AWS
/// config the references are left unchecked rather than called wrong.
pub async fn check_aws(config: &Config) -> Result<AwsCheck> {
    let profiles = load_profiles()?;
    let (aws_path, _) = AwsConfigLoader::new()?.config_source();
    let collisions = name_collisions(&listed_profiles(&profiles, config), config)
        .into_iter()
        .map(|(name, error)| (format!("auth.{name}"), error))
        .collect();
    let unknown = aws_path
        .exists()
        .then(|| unknown_aws_profiles(&profiles, config));
    Ok(AwsCheck {
        collisions,
        unknown,
        aws_config: aws_path,
    })
}

/// The profile that `policy` names, when the section fits it and this user.
pub fn check_diagnosis(policy: &Policy) -> Result<Profile, Denied> {
    let profiles = load_profiles().map_err(|_| Denied::Unchecked)?;
    let profile = find_profile(&profiles, &policy.profile).ok_or_else(|| {
        Denied::Section(format!(
            "profile {} is not in the AWS files",
            policy.profile
        ))
    })?;
    policy.check_section(rustix::process::geteuid().as_raw(), &profile)?;
    Ok(profile)
}

/// Every `[auth.*]` name that a listed AWS profile has too, with the error it
/// is.
pub fn name_collisions(profiles: &[Profile], config: &Config) -> Vec<(String, CoreError)> {
    config
        .auth
        .keys()
        .filter(|name| profiles.iter().any(|profile| profile.name() == *name))
        .map(|name| {
            let error = CoreError::AuthNamedLikeAwsProfile(name.clone());
            (name.clone(), error)
        })
        .collect()
}

/// An AWS profile that the configuration names: in an `aws_profile`, or in the
/// reference to a secret that AWS holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsReference {
    /// `api.signed`, `mcp`.
    pub section: String,
    /// The key as the section has it: `aws_profile`, `env.SITE_PASS`.
    key: String,
    pub profile: String,
}

impl AwsReference {
    /// `[auth.site] env.SITE_PASS`.
    pub fn place(&self) -> String {
        format!("[{}] {}", self.section, self.key)
    }
}

/// Every AWS profile the configuration names, read off the serialized types as
/// `known_keys.rs` reads the keys: one that a new key names is there without
/// anyone listing it.
pub fn aws_references(config: &Config) -> Vec<AwsReference> {
    let file = serde_json::to_value(config).expect("the configuration serializes");
    let mut found = Vec::new();
    for (table, value) in file.as_object().into_iter().flatten() {
        if NAMED.contains(&table.as_str()) {
            for (name, entry) in value.as_object().into_iter().flatten() {
                find_references(entry, &format!("{table}.{name}"), "", &mut found);
            }
        } else {
            find_references(value, table, "", &mut found);
        }
    }
    found
}

/// The keys of a section whose values are a person's own text, whatever they
/// look like.
const TEXTS: [&str; 3] = ["description", "headers", "mappings"];

/// The references of `table`, which is at `path` in `section`.
fn find_references(table: &Value, section: &str, path: &str, found: &mut Vec<AwsReference>) {
    for (key, value) in table.as_object().into_iter().flatten() {
        if path.is_empty() && TEXTS.contains(&key.as_str()) {
            continue;
        }
        find_references(value, section, &format!("{path}{key}."), found);
        let Some(text) = value.as_str() else { continue };
        let profile = if key == "aws_profile" {
            text.to_owned()
        } else if let Ok(SecretRef::Aws(reference)) = SecretRef::parse(text) {
            reference.aws_profile
        } else {
            continue;
        };
        found.push(AwsReference {
            section: section.to_owned(),
            key: format!("{path}{key}"),
            profile,
        });
    }
}

/// The references a command would find no profile for. Only meaningful when the
/// AWS config exists: without it every name but `default` is unverified rather
/// than wrong.
fn unknown_aws_profiles(profiles: &[Profile], config: &Config) -> Vec<AwsReference> {
    aws_references(config)
        .into_iter()
        .filter(|reference| find_profile(profiles, &reference.profile).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "[auth.github]\nkind = \"token\"\ntoken = \"op://Agent/gh/credential\"\n\n\
         [api.signed]\nbase_url = \"https://x.execute-api.ap-northeast-1.amazonaws.com\"\naws_profile = \"dev\"\n\n\
         [s3.assets]\naws_profile = \"gone\"\n";

    #[test]
    fn an_auth_named_like_an_aws_profile_collides() {
        let config = Config::parse(CONFIG).unwrap();
        let collisions = name_collisions(&[Profile::new("dev"), Profile::new("github")], &config);
        assert_eq!(collisions.len(), 1);
        assert_eq!(collisions[0].0, "github");
        assert!(collisions[0].1.to_string().contains("[auth.github]"));
        assert!(name_collisions(&[Profile::new("dev")], &config).is_empty());
    }

    #[test]
    fn only_the_references_to_a_missing_profile_are_unknown() {
        let config = Config::parse(CONFIG).unwrap();
        assert_eq!(
            unknown_aws_profiles(&[Profile::new("dev")], &config),
            [AwsReference {
                section: "s3.assets".into(),
                key: "aws_profile".into(),
                profile: "gone".into()
            }]
        );
    }

    /// An `aws_profile` is a name, whatever it looks like, and a text is none.
    #[test]
    fn a_reference_is_no_aws_profile_and_a_text_no_reference() {
        let config = Config::parse(
            r#"
            [api.a]
            base_url = "https://x.example"
            description = "aws-secrets://text/x"
            headers = { aws_profile = "text" }
            [onepassword.mappings]
            aws_profile = "text"
            [s3.b]
            aws_profile = "op://Agent/aws/profile"
            [mcp]
            tools = ["list_apis"]
            [mcp.clients.headers]
            token = "aws-secrets://dev/x"
            tools = ["list_apis"]
            "#,
        )
        .unwrap();
        let named: Vec<String> = aws_references(&config)
            .iter()
            .map(|reference| format!("{} {}", reference.place(), reference.profile))
            .collect();
        assert_eq!(
            named,
            [
                "[s3.b] aws_profile op://Agent/aws/profile",
                "[mcp] clients.headers.token dev"
            ]
        );
    }

    /// Whatever names a profile is followed, inside a secret's reference too,
    /// and said with the key that is written in the file.
    #[test]
    fn every_key_that_names_an_aws_profile_is_a_reference() {
        let config = Config::parse(
            r#"
            [auth.login]
            kind = "oauth"
            grant_type = "client_credentials"
            token_url = "https://as.example.com/token"
            client_id = "id"
            client_secret = "aws-secrets://p1/login#secret"
            [auth.issued]
            kind = "token"
            token = "aws-ssm://p2/issued/key?region=us-east-1"
            [auth.site]
            kind = "secrets"
            env = { SITE_USER = "op://Agent/site/username", SITE_PASS = "aws-secrets://p3/site" }
            [data.lake]
            aws_profile = "p4"
            sources = [{ name = "a", path = "s3://b/a.csv" }]
            [db.app]
            engine = "mysql"
            host = "db.example.com"
            database = "app"
            username = "aws-ssm://p5/user"
            password = "aws-ssm://p6/password"
            tunnel = { kind = "ssm", aws_profile = "p7", instance_id = "i-1" }
            [mcp]
            tools = ["list_apis"]
            [mcp.clients.reader]
            token = "aws-secrets://p8/reader"
            tools = ["list_apis"]
            "#,
        )
        .unwrap();
        let named: Vec<String> = aws_references(&config)
            .iter()
            .map(|reference| format!("{} {}", reference.place(), reference.profile))
            .collect();
        assert_eq!(
            named,
            [
                "[auth.issued] token p2",
                "[auth.login] client_secret p1",
                "[auth.site] env.SITE_PASS p3",
                "[data.lake] aws_profile p4",
                "[db.app] username p5",
                "[db.app] password p6",
                "[db.app] tunnel.aws_profile p7",
                "[mcp] clients.reader.token p8",
            ]
        );
    }
}
