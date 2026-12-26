//! `~/.config/kurama/config.toml`.
//!
//! ```toml
//! [core]
//! log_level = "info"
//!
//! [aws.session_name]
//! template = "{prefix}-{readonly}-{profile}"
//!
//! [aws.session_cache]
//! enabled = true
//! duration = 43200
//!
//! [onepassword]
//! item_name = "aws_cm"
//! vault = "Agent"
//!
//! [auth.github]          # an OAuth credential source, see `api`
//! kind = "oauth"
//! grant_type = "authorization_code"
//! auth_url = "https://github.com/login/oauth/authorize"
//! token_url = "https://github.com/login/oauth/access_token"
//! client_id = "Iv1.xxxxxxxx"
//!
//! [api.github]           # an API `kurama api` calls with that source
//! base_url = "https://api.github.com"
//! ```
//!
//! `[core]` holds settings that do not depend on a provider, `[aws]` the AWS
//! settings, `[onepassword]` the 1Password CLI, `[auth.*]` the credential
//! sources that are not AWS profiles and `[api.*]` the APIs. An unknown key
//! is a `CONFIG_INVALID` error that names the key and its line, so a
//! misspelled or outdated key never goes unnoticed. A key this kurama reads
//! in other sections also names those sections, so a key written for a newer
//! kurama reads as an old binary and not only as a typo.

pub mod agent;
pub mod api;
pub mod audit;
pub mod auth;
pub mod aws;
mod changed_keys;
pub mod check;
pub mod constants;
pub mod core;
pub mod data;
pub mod db;
mod diff;
pub mod edit;
pub mod input;
pub mod inventory;
mod known_keys;
mod layout;
pub mod mcp;
pub mod obsidian;
pub use db::{
    DbAuth, DbConnection, DbEngine, DbTls, IamSection, InstanceRef, ServerDatabase, SqliteDatabase,
};
pub mod onepassword;
pub mod openapi;
pub mod references;
pub mod saved;
pub mod tui;
pub mod writer;

pub use api::{ApiDescription, ApiProfile, ApiToml, SpecSource};
pub use auth::AuthToml;
pub use aws::AwsConfig;
pub use onepassword::OnePasswordConfig;

use crate::adapters::error::CoreError;
use crate::adapters::utils::path;
use crate::domain::functions::found_file::{is_data_path, is_sqlite_path};
use crate::domain::functions::pasted_key::describe_hidden;
use crate::domain::types::AuthSource;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use toml::Spanned;
use toml::de::DeTable;
use tracing::debug;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub core: core::CoreConfig,
    #[serde(default)]
    pub openapi: openapi::OpenApiConfig,
    #[serde(default)]
    pub aws: AwsConfig,
    #[serde(default)]
    pub onepassword: OnePasswordConfig,
    /// Credential sources that are not AWS profiles, by name.
    #[serde(default)]
    pub auth: BTreeMap<String, AuthToml>,
    /// APIs `kurama api` calls, by name.
    #[serde(default)]
    pub api: BTreeMap<String, ApiToml>,
    #[serde(default)]
    pub data: BTreeMap<String, data::DataWorkspace>,
    /// Databases `kurama db` reads, by name.
    #[serde(default)]
    pub db: BTreeMap<String, db::DbSection>,
    #[serde(default)]
    pub s3: BTreeMap<String, data::S3Connection>,
    /// What an agent's run may do without a person.
    #[serde(default)]
    pub agent: agent::AgentConfig,
    /// Which calls the audit log records.
    #[serde(default)]
    pub audit: audit::AuditConfig,
    /// What `kurama mcp` offers, and where `--listen` listens.
    #[serde(default)]
    pub mcp: mcp::McpConfig,
    /// The vault `kurama obsidian` reads, and the folders it may read.
    #[serde(default)]
    pub obsidian: Option<obsidian::ObsidianConfig>,
    /// How the screens use the terminal.
    #[serde(default)]
    pub tui: tui::TuiConfig,
    /// `auth`, `api` and `db` typed, the first time anything asks:
    /// `Config::parse` does, through `validate`, so a loaded configuration
    /// is typed where the file is read and never again. Whatever builds a
    /// `Config` -- `parse`, `config check` reading sections one by one, the
    /// writer's candidate -- gets the same values without a step to forget.
    /// A section inserted after the first read is not seen: only tests
    /// build a `Config` by hand, and they insert before they read.
    #[serde(skip)]
    typed: OnceLock<Typed>,
}

/// Each `[auth.*]`, `[api.*]` and `[db.*]` section as its typed value, or
/// the message that says why it has none. A configuration `Config::parse`
/// accepted holds no message; one `config check` read section by section
/// may.
#[derive(Debug, Clone)]
struct Typed {
    auth: BTreeMap<String, std::result::Result<AuthSource, String>>,
    api: BTreeMap<String, std::result::Result<ApiProfile, String>>,
    db: BTreeMap<String, std::result::Result<DbConnection, String>>,
}

impl Typed {
    fn of(config: &Config) -> Self {
        Self {
            auth: config
                .auth
                .iter()
                .map(|(name, auth)| (name.clone(), auth.typed(name)))
                .collect(),
            // The cross-section rules read what each `[auth.*]` declares --
            // its `kind`, typed by serde, and its `header` -- so an API that
            // names a `secrets` source is a problem of its own even while
            // that source has another.
            api: config
                .api
                .iter()
                .map(|(name, api)| (name.clone(), api.typed(name, &config.auth)))
                .collect(),
            db: config
                .db
                .iter()
                .map(|(name, section)| {
                    let connection = section.connection().map_err(|error| error.to_string());
                    (name.clone(), connection)
                })
                .collect(),
        }
    }
}

/// The typed values of one kind of section, without the ones that did not
/// type.
fn valid<T>(
    sections: &BTreeMap<String, std::result::Result<T, String>>,
) -> impl Iterator<Item = (&String, &T)> {
    sections
        .iter()
        .filter_map(|(name, typed)| typed.as_ref().ok().map(|typed| (name, typed)))
}

impl Config {
    pub async fn load() -> Result<Self> {
        let (path, named) = Self::config_source()?;
        Self::load_from(&path, named).await
    }

    /// The configuration at `path`. `named` says the user pointed at it, and
    /// only a named file has to exist.
    async fn load_from(path: &Path, named: bool) -> Result<Self> {
        debug!(path = ?path, "Loading kurama configuration");
        let Some(content) = Self::read_source(path, named).await? else {
            debug!(path = ?path, "Config file not found, using default configuration");
            return Ok(Self::default());
        };
        let config = Self::parse(&content)?;
        debug!(
            session_cache_enabled = config.aws.session_cache.enabled,
            onepassword_enabled = config.onepassword.enabled,
            "Configuration loaded"
        );
        Ok(config)
    }

    /// The text of the file at `path`; `None` when it is the default location
    /// and absent, which is the configuration of someone who has not written
    /// one. A file the user named has to exist.
    pub(crate) async fn read_source(path: &Path, named: bool) -> Result<Option<String>> {
        match tokio::fs::read_to_string(path).await {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !named => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(CoreError::config(
                format!("configuration file does not exist: {}", path.display()),
            )
            .into()),
            // A directory or a permission error is the same class of mistake,
            // so it must not reach the caller as an untyped I/O error.
            Err(error) => {
                Err(CoreError::config(format!("cannot read {}: {error}", path.display())).into())
            }
        }
    }

    /// Parse and validate the content of a config file.
    ///
    /// Syntax errors and unknown keys become one line naming the line number.
    pub fn parse(content: &str) -> Result<Self> {
        let config = Self::read(content).map_err(|error| read_error(content, &error))?;
        config.validate()?;
        Ok(config)
    }

    /// The configuration that `content` writes, its values not validated.
    fn read(content: &str) -> std::result::Result<Self, toml::de::Error> {
        Self::read_document(DeTable::parse(content)?)
    }

    /// What every read of config.toml goes through, also that of one section.
    fn read_document(document: Spanned<DeTable<'_>>) -> std::result::Result<Self, toml::de::Error> {
        known_keys::check_tables(document.get_ref())?;
        Self::deserialize(toml::de::Deserializer::from(document))
    }

    pub fn config_path() -> Result<PathBuf> {
        Self::config_source().map(|(path, _)| path)
    }

    /// The file kurama reads, and whether the user named it. Only a named file
    /// must exist; the default location may be absent. Both answers come from
    /// here so no caller can re-derive the precedence and disagree.
    pub(crate) fn config_source() -> Result<(PathBuf, bool)> {
        // Priority: named path > default XDG config directory.
        // A named file must exist; the default location may be absent.
        match std::env::var("KURAMA_CONFIG_PATH") {
            // An exported but empty variable names nothing.
            Ok(custom) if !custom.is_empty() => Ok((PathBuf::from(custom), true)),
            // Force XDG config directory for all platforms (~/.config/)
            _ => Ok((path::get_kurama_config_dir()?.join("config.toml"), false)),
        }
    }

    /// Validate the configuration values. Failures are `CONFIG_INVALID` (exit 2).
    pub fn validate(&self) -> Result<()> {
        match self.problems().into_iter().next() {
            Some((_, error)) => Err(error.into()),
            None => Ok(()),
        }
    }

    /// Every value the types accepted but kurama cannot use, each with the
    /// section it is in (`api.github`), in the order `validate` reports the
    /// first. A section yields one problem at most: what it checks later may
    /// depend on what it checked first.
    pub fn problems(&self) -> Vec<(String, CoreError)> {
        let mut problems = Vec::new();
        let duration = self.aws.session_cache.duration;
        if !(900..=129600).contains(&duration) {
            problems.push((
                "aws.session_cache".to_owned(),
                CoreError::config(format!(
                    "[aws.session_cache] duration must be between 900 and 129600 seconds, got: {duration}"
                )),
            ));
        }
        if self.onepassword.timeout == 0 {
            problems.push((
                "onepassword".to_owned(),
                CoreError::config("[onepassword] timeout must be at least 1 second"),
            ));
        }
        if let Err(error) = self.agent.validate() {
            problems.push((
                "agent".to_owned(),
                CoreError::config(format!("[agent] {error}")),
            ));
        }
        if let Err(error) = self.audit.validate() {
            problems.push((
                "audit".to_owned(),
                CoreError::config(format!("[audit] {error}")),
            ));
        }
        if let Err(error) = self.mcp.validate() {
            problems.push((
                "mcp".to_owned(),
                CoreError::config(format!("[mcp] {error}")),
            ));
        }
        for (key, name) in self.mcp.unknown_resources(
            &|name| self.api.contains_key(name),
            &|name| self.db.contains_key(name),
            &|name| self.data.contains_key(name),
        ) {
            problems.push((
                // Its own section name, like `mcp.tools` below.
                format!("mcp.{key}"),
                CoreError::config(format!(
                    "[mcp] {key} names {name:?}, and the configuration has no such section"
                )),
            ));
        }
        if let Some(tool) = self
            .mcp
            .obsidian_tool_without_a_vault(self.obsidian.is_some())
        {
            problems.push((
                // Its own section name: `config check` drops it when it is
                // only there because `[obsidian]` did not read.
                "mcp.tools".to_owned(),
                CoreError::config(format!(
                    "[mcp] tools names {tool:?}, which reads the vault an [obsidian] section names, and there is none"
                )),
            ));
        }
        if let Some(Err(error)) = self
            .obsidian
            .as_ref()
            .map(obsidian::ObsidianConfig::validate)
        {
            problems.push((
                "obsidian".to_owned(),
                CoreError::config(format!("[obsidian] {error}")),
            ));
        }
        let typed = self.typed();
        let mut check = |kind: &str, name: &str, result: std::result::Result<(), String>| {
            let read_as_a_file = match kind {
                "db" => is_sqlite_path(name),
                "data" => is_data_path(name),
                _ => false,
            };
            // A hidden character is refused here, so that every other text can
            // name a section as it is.
            let unusable = describe_hidden(name).or_else(|| {
                read_as_a_file.then(|| {
                    format!(
                        "`kurama {kind}` opens a file of that name and never reads this section: give it a name without `/` and without a file extension"
                    )
                })
            });
            let problem = match unusable {
                Some(why) => Some(CoreError::config(format!(
                    "the name of [{kind}.{name:?}]: {why}"
                ))),
                None => result.err().map(in_section(kind, name)),
            };
            problems.extend(problem.map(|error| (format!("{kind}.{name}"), error)));
        };
        for (name, auth) in &typed.auth {
            check("auth", name, failure(auth));
        }
        for (name, api) in &typed.api {
            check("api", name, failure(api));
        }
        for (name, workspace) in &self.data {
            let result = workspace
                .validate()
                .map_err(|error| error.to_string())
                .and_then(|()| match &workspace.s3_source {
                    Some(source) if !self.s3.contains_key(source) => {
                        Err("unknown s3_source".to_owned())
                    }
                    _ => Ok(()),
                });
            check("data", name, result);
        }
        for (name, connection) in &self.s3 {
            check(
                "s3",
                name,
                connection.validate().map_err(|error| error.to_string()),
            );
        }
        for (name, connection) in &typed.db {
            check("db", name, failure(connection));
        }
        problems
    }

    fn typed(&self) -> &Typed {
        self.typed.get_or_init(|| Typed::of(self))
    }

    /// The `[auth.<name>]` source; `None` when there is none.
    pub fn auth_source(&self, name: &str) -> Option<&AuthSource> {
        self.typed().auth.get(name)?.as_ref().ok()
    }

    /// Every `[auth.*]` source, sorted by name.
    pub fn auth_sources(&self) -> Vec<AuthSource> {
        valid(&self.typed().auth)
            .map(|(_, source)| source.clone())
            .collect()
    }

    /// The `[api.<name>]` profile; `None` when there is none.
    pub fn api_profile(&self, name: &str) -> Option<&ApiProfile> {
        self.typed().api.get(name)?.as_ref().ok()
    }

    /// Every `[api.*]` profile, sorted by name.
    pub fn api_profiles(&self) -> Vec<ApiProfile> {
        valid(&self.typed().api)
            .map(|(_, api)| api.clone())
            .collect()
    }

    /// The `[db.<name>]` connection; `None` when there is none.
    pub fn db_connection(&self, name: &str) -> Option<&DbConnection> {
        self.typed().db.get(name)?.as_ref().ok()
    }

    /// Every `[db.*]` connection with its name, sorted by name.
    pub fn db_connections(&self) -> impl Iterator<Item = (&String, &DbConnection)> {
        valid(&self.typed().db)
    }
}

/// Why a section did not type, if it did not.
fn failure<T>(typed: &std::result::Result<T, String>) -> std::result::Result<(), String> {
    typed.as_ref().map(drop).map_err(Clone::clone)
}

/// A validation failure inside `[<kind>.<name>]`, prefixed with the section.
fn in_section<E: std::fmt::Display>(kind: &str, name: &str) -> impl FnOnce(E) -> CoreError {
    let section = format!("[{kind}.{name}]");
    move |error| CoreError::config(format!("{section} {error}"))
}

/// A document serde could not read, as one line naming the line number; an
/// unknown key that another section reads says which sections do.
pub(crate) fn read_error(content: &str, error: &toml::de::Error) -> CoreError {
    let refused = describe(error);
    let message = match line_of(content, error.span()) {
        Some(line) => format!("config.toml line {line}: {refused}"),
        None => format!("config.toml: {refused}"),
    };
    let Some(key) = unknown_key(error.message()) else {
        return CoreError::config(message);
    };
    match known_keys::sections_reading(key) {
        sections if sections.is_empty() => CoreError::config(message),
        sections => CoreError::KeyOfAnotherSection {
            message,
            key: key.to_owned(),
            sections,
        },
    }
}

/// What serde refuses, on one line and without the value it quotes, which may
/// be a secret in the wrong place. An unknown key is named, and so is the sign
/// a message of the parser begins with (`` `_` may only go between digits ``).
pub(crate) fn describe(error: &toml::de::Error) -> String {
    let message = error.message().replace(['\r', '\n'], " ");
    match message.rsplit_once(", expected ") {
        Some((found, expected)) if unknown_key(found).is_none() && !found.starts_with('`') => {
            let kind = found.split(['"', '`']).next().unwrap_or_default();
            format!("{}, expected {expected}", kind.trim_end())
        }
        _ => message,
    }
}

/// The 1-based line a byte span of `content` starts on.
pub(crate) fn line_of(content: &str, span: Option<std::ops::Range<usize>>) -> Option<usize> {
    span.map(|span| content[..span.start].matches('\n').count() + 1)
}

/// The key serde refused as unknown (`unknown field `x`, expected ...`).
fn unknown_key(message: &str) -> Option<&str> {
    message
        .strip_prefix("unknown field `")?
        .split_once('`')
        .map(|(key, _)| key)
}

pub(super) const fn default_true() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;

    fn configuration_error(result: Result<Config>) -> String {
        let error = result.expect_err("configuration accepted");
        assert!(
            matches!(
                error.downcast_ref::<CoreError>(),
                Some(CoreError::Configuration(_))
            ),
            "not a configuration error: {error:#}"
        );
        error.to_string()
    }

    mod unknown_keys {
        use super::*;

        #[rstest::rstest]
        #[case(
            "[core]\nlog_level = \"info\"\n\n[mfa.onepassword]\nvault = \"Agent\"",
            "config.toml line 4: unknown field `mfa`"
        )]
        #[case(
            "[core]\nrole_duration = 3600",
            "config.toml line 2: unknown field `role_duration`"
        )]
        #[case(
            "[aws.session_cache]\nenable = false",
            "config.toml line 2: unknown field `enable`"
        )]
        #[case(
            "[onepassword]\nvalut = \"Agent\"",
            "config.toml line 2: unknown field `valut`"
        )]
        #[case("[ui]\ntheme = \"dark\"", "config.toml line 1: unknown field `ui`")]
        fn unknown_key_is_a_one_line_configuration_error(
            #[case] content: &str,
            #[case] expected: &str,
        ) {
            let message = configuration_error(Config::parse(content));
            assert!(message.contains(expected), "{message}");
            assert!(!message.contains('\n'), "{message}");
        }

        /// `format` is a key of `[auth.*]`, so under `[api.*]` it is misplaced
        /// or written for a newer kurama; the error keeps the key and where
        /// this kurama reads it, and never the value.
        #[test]
        fn a_key_of_another_section_names_the_sections_that_read_it() {
            let error = Config::parse(
                "[api.example]\nbase_url = \"https://api.example.com\"\nformat = \"Bearer {token}\"\n",
            )
            .expect_err("configuration accepted");
            match error.downcast_ref::<CoreError>() {
                Some(CoreError::KeyOfAnotherSection {
                    message,
                    key,
                    sections,
                }) => {
                    assert!(
                        message.contains("config.toml line 3: unknown field `format`"),
                        "{message}"
                    );
                    assert_eq!(key, "format");
                    assert!(sections.iter().any(|section| section == "[auth.*]"));
                    assert!(!format!("{error:#}").contains("Bearer"), "{error:#}");
                }
                _ => panic!("not a key of another section: {error:#}"),
            }
        }

        #[test]
        fn current_layout_parses() {
            let config = Config::parse(
                "[core]\nlog_level = \"debug\"\n\n\
                 [aws.session_name]\nprefix = \"team\"\n\n\
                 [aws.session_cache]\nenabled = false\n\n\
                 [onepassword]\nvault = \"Agent\"\n\n\
                 [onepassword.mappings]\ndefault = \"personal\"\n",
            )
            .unwrap();
            assert_eq!(config.core.log_level, Some(core::LogLevel::Debug));
            assert_eq!(config.aws.session_name.prefix, "team");
            assert!(!config.aws.session_cache.enabled);
            assert_eq!(config.onepassword.vault.as_deref(), Some("Agent"));
            assert_eq!(config.onepassword.mappings.len(), 1);
        }
    }

    mod session_name {
        use super::*;

        #[test]
        fn parses_full_section() {
            let config = Config::parse(
                "[aws.session_name]\ntemplate = \"claude-{profile}\"\nprefix = \"myteam\"\nreadonly_indicator = \"readonly\"\n",
            )
            .unwrap();
            assert_eq!(config.aws.session_name.template, "claude-{profile}");
            assert_eq!(config.aws.session_name.prefix, "myteam");
            assert_eq!(config.aws.session_name.readonly_indicator, "readonly");
        }

        #[test]
        fn defaults_apply_when_section_is_absent() {
            let config = Config::parse("").unwrap();
            assert_eq!(
                config.aws.session_name.template,
                "{prefix}-{readonly}-{profile}"
            );
            assert_eq!(config.aws.session_name.prefix, "kurama");
            assert_eq!(config.aws.session_name.readonly_indicator, "ro");
        }

        #[test]
        fn partial_section_fills_missing_keys_with_defaults() {
            let config = Config::parse("[aws.session_name]\ntemplate = \"fixed-name\"\n").unwrap();
            assert_eq!(config.aws.session_name.template, "fixed-name");
            assert_eq!(config.aws.session_name.prefix, "kurama");
        }

        /// Each key a section leaves out gets its own default, not the
        /// default of the whole section.
        #[test]
        fn a_section_naming_only_the_prefix_keeps_the_other_defaults() {
            let config = Config::parse("[aws.session_name]\nprefix = \"team\"\n").unwrap();
            assert_eq!(
                config.aws.session_name.template,
                "{prefix}-{readonly}-{profile}"
            );
            assert_eq!(config.aws.session_name.prefix, "team");
            assert_eq!(config.aws.session_name.readonly_indicator, "ro");
        }

        #[test]
        fn session_name_is_typed_when_read() {
            let config =
                Config::parse("[aws.session_name]\ntemplate = \"claude-{profile}\"\n").unwrap();
            let domain = &config.aws.session_name;
            assert_eq!(domain.template, "claude-{profile}");
            assert_eq!(domain.prefix, "kurama");
            assert_eq!(domain.max_length, 64);
        }

        #[test]
        fn unknown_placeholder_is_a_configuration_error() {
            let message = configuration_error(Config::parse(
                "[aws.session_name]\ntemplate = \"{prefix}-{user}\"\n",
            ));
            assert!(message.contains("{user}"), "{message}");
        }
    }

    mod session_cache {
        use super::*;

        #[rstest::rstest]
        #[case("")]
        #[case("[aws.session_cache]")]
        fn defaults(#[case] content: &str) {
            let config = Config::parse(content).unwrap();
            assert!(config.aws.session_cache.enabled);
            assert_eq!(config.aws.session_cache.duration, 43200);
        }

        #[rstest::rstest]
        #[case(899)]
        #[case(129601)]
        fn rejects_invalid_duration(#[case] duration: u64) {
            let message = configuration_error(Config::parse(&format!(
                "[aws.session_cache]\nduration = {duration}"
            )));
            assert!(message.contains("[aws.session_cache]"), "{message}");
        }

        #[rstest::rstest]
        #[case(900)]
        #[case(129600)]
        fn accepts_limits_and_disable(#[case] duration: u64) {
            let config = Config::parse(&format!(
                "[aws.session_cache]\nenabled = false\nduration = {duration}"
            ))
            .unwrap();
            assert!(!config.aws.session_cache.enabled);
            assert_eq!(config.aws.session_cache.duration, duration);
        }
    }

    mod onepassword {
        use super::*;

        #[test]
        fn vault_parses() {
            let config =
                Config::parse("[onepassword]\nitem_name = \"aws_cm\"\nvault = \"Agent\"\n")
                    .unwrap();
            assert_eq!(config.onepassword.vault, Some("Agent".to_string()));
        }

        #[test]
        fn vault_defaults_to_none() {
            let config = Config::parse("[onepassword]\nitem_name = \"aws_cm\"\n").unwrap();
            assert_eq!(config.onepassword.vault, None);
        }

        /// A section that names only the item still gets the CLI, the
        /// deadline and the field labels kurama reads by default.
        #[test]
        fn a_section_naming_only_the_item_keeps_every_other_default() {
            let config = Config::parse(
                "[onepassword]\nitem_name = \"aws_cm\"\n\n[onepassword.field_names]\naccess_key_id = \"key\"\n",
            )
            .unwrap();
            let onepassword = &config.onepassword;
            assert_eq!(onepassword.cli_path, "op");
            assert_eq!(onepassword.timeout, 30);
            assert_eq!(onepassword.field_names.access_key_id, "key");
            assert_eq!(
                onepassword.field_names.secret_access_key,
                "secret_access_key"
            );

            let bare = Config::parse("[onepassword]\nitem_name = \"aws_cm\"\n").unwrap();
            assert_eq!(bare.onepassword.field_names.access_key_id, "access_key_id");
        }

        /// The item for a profile's keys or for a device's code: a mapping of
        /// the thing itself, then of what it goes by otherwise, then the
        /// default item.
        #[test]
        fn an_item_follows_the_mappings_then_the_default() {
            use crate::domain::Profile;
            let config = Config::parse(
                "[onepassword]\nitem_name = \"shared\"\n\n[onepassword.mappings]\n\
                 dev = \"dev-item\"\nwork = \"work-item\"\nalice = \"alice-item\"\n",
            )
            .unwrap();
            let profile = |name: &str, source: &str| {
                let mut profile = Profile::new(name);
                profile.set_source_profile(source);
                profile.set_role_arn("arn:aws:iam::123456789012:role/Ops");
                profile
            };
            let alice = "arn:aws:iam::123456789012:mfa/alice";
            let bob = "arn:aws:iam::123456789012:mfa/bob";

            let items = &config.onepassword;
            assert_eq!(items.keys_item(&profile("dev", "work")), Some("dev-item"));
            assert_eq!(items.keys_item(&profile("ops", "work")), Some("work-item"));
            assert_eq!(items.keys_item(&profile("ops", "default")), Some("shared"));
            assert_eq!(items.keys_item(&Profile::new("ops")), Some("shared"));
            assert_eq!(items.code_item(alice), Some("alice-item"));
            assert_eq!(items.code_item(bob), Some("shared"));

            let unnamed =
                Config::parse("[onepassword]\n\n[onepassword.mappings]\nalice = \"alice-item\"\n")
                    .unwrap()
                    .onepassword;
            assert_eq!(unnamed.keys_item(&Profile::new("ops")), None);
            assert_eq!(unnamed.code_item(alice), Some("alice-item"));
            assert_eq!(unnamed.code_item(bob), None);
            let off = Config::parse("[onepassword]\nenabled = false\nitem_name = \"shared\"\n")
                .unwrap()
                .onepassword;
            assert_eq!(off.keys_item(&Profile::new("ops")), None);
            assert_eq!(off.code_item(alice), None);
        }
    }

    mod auth_and_api {
        use super::*;

        const SECTIONS: &str = "[auth.github]\nkind = \"oauth\"\ngrant_type = \"authorization_code\"\n\
             auth_url = \"https://github.com/login/oauth/authorize\"\n\
             token_url = \"https://github.com/login/oauth/access_token\"\nclient_id = \"Iv1.abc\"\n\n\
             [api.github]\nbase_url = \"https://api.github.com\"\n";

        #[test]
        fn sections_parse_and_resolve_each_other() {
            let config = Config::parse(SECTIONS).unwrap();
            let AuthSource::OAuth(client) = config.auth_source("github").cloned().unwrap() else {
                panic!("expected an oauth source");
            };
            assert_eq!(client.client_id, "Iv1.abc");
            let api = config.api_profile("github").cloned().unwrap();
            assert_eq!(api.auth.as_deref(), Some("github"));
            assert!(config.auth_source("missing").is_none());
            assert!(config.api_profile("missing").is_none());
            assert_eq!(config.auth_sources().len(), 1);
            assert_eq!(config.api_profiles().len(), 1);
        }

        /// The sections are typed when the file is read: a second read is
        /// the same value, not the section typed again.
        #[test]
        fn sections_are_typed_once() {
            let config = Config::parse(&format!(
                "{SECTIONS}\n[db.local]\nengine = \"sqlite\"\npath = \"/tmp/x.db\"\n"
            ))
            .unwrap();
            assert!(std::ptr::eq(
                config.auth_source("github").unwrap(),
                config.auth_source("github").unwrap()
            ));
            assert!(std::ptr::eq(
                config.api_profile("github").unwrap(),
                config.api_profile("github").unwrap()
            ));
            assert!(std::ptr::eq(
                config.db_connection("local").unwrap(),
                config.db_connections().next().unwrap().1
            ));
        }

        #[test]
        fn invalid_sections_are_configuration_errors_naming_the_section() {
            let message = configuration_error(Config::parse(
                "[auth.svc]\nkind = \"oauth\"\ngrant_type = \"client_credentials\"\nclient_id = \"id\"\n",
            ));
            assert!(
                message.contains("[auth.svc] issuer or token_url is required"),
                "{message}"
            );
            let message = configuration_error(Config::parse(
                "[api.svc]\nbase_url = \"https://x\"\nauth = \"nope\"\n",
            ));
            assert!(
                message.contains("[api.svc] auth names no [auth.*] section"),
                "{message}"
            );
            let message = configuration_error(Config::parse(
                "[auth.svc]\nkind = \"oauth\"\nclient_id = \"id\"\n",
            ));
            assert!(
                message.contains("[auth.svc] grant_type is required"),
                "{message}"
            );
        }
    }

    /// Sets `KURAMA_CONFIG_PATH` and puts it back when it drops, so an async
    /// test can await in between.
    struct PathEnv {
        previous: Option<std::ffi::OsString>,
    }

    impl PathEnv {
        fn set(custom: Option<&str>) -> Self {
            let previous = std::env::var_os("KURAMA_CONFIG_PATH");
            test_env::set_or_remove("KURAMA_CONFIG_PATH", custom);
            Self { previous }
        }
    }

    impl Drop for PathEnv {
        fn drop(&mut self) {
            test_env::set_or_remove("KURAMA_CONFIG_PATH", self.previous.as_ref());
        }
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn a_named_file_that_does_not_exist_is_a_configuration_error() {
        let _env = PathEnv::set(Some("/nonexistent/kurama/config.toml"));
        let message = configuration_error(Config::load().await);
        assert!(
            message.contains("does not exist: /nonexistent/kurama/config.toml"),
            "{message}"
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn a_path_that_names_a_directory_is_a_configuration_error() {
        let dir = tempfile::tempdir().unwrap();
        let _env = PathEnv::set(Some(dir.path().to_str().unwrap()));
        let message = configuration_error(Config::load().await);
        assert!(message.contains("cannot read "), "{message}");
    }

    #[test]
    #[serial_test::serial]
    fn a_custom_path_names_the_file() {
        let _env = PathEnv::set(Some("/somewhere/else.toml"));
        let (path, named) = Config::config_source().unwrap();
        assert_eq!(path, PathBuf::from("/somewhere/else.toml"));
        assert!(named, "KURAMA_CONFIG_PATH names the file it points at");
    }

    #[test]
    #[serial_test::serial]
    fn an_exported_but_empty_path_names_nothing() {
        let _env = PathEnv::set(Some(""));
        let (path, named) = Config::config_source().unwrap();
        assert!(path.ends_with("config.toml"), "{path:?}");
        assert!(!named, "the default location may be absent");
    }

    /// The default location may be absent: that is the configuration of
    /// someone who has not written one, not an error. A file the user named
    /// has to exist.
    #[tokio::test]
    async fn only_a_named_file_has_to_exist() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("config.toml");

        let config = Config::load_from(&absent, false)
            .await
            .expect("an absent default file is the default configuration");
        assert!(config.aws.session_cache.enabled);
        assert!(config.data.is_empty());

        let message = configuration_error(Config::load_from(&absent, true).await);
        assert!(message.contains("does not exist"), "{message}");
    }

    /// A question for a key says which section gets it: with an escape in the
    /// name of one, that line could say anything.
    #[rstest::rstest]
    #[case(
        "[auth.\"gh\\u001b[2K\"]\nkind = \"token\"\ntoken = \"op://V/i/f\"",
        "the name of [auth.\"gh\\u{1b}[2K\"]: it holds U+001B"
    )]
    #[case(
        "[api.\"a\\nb\"]\nbase_url = \"https://api.example.com\"",
        "the name of [api.\"a\\nb\"]: it holds U+000A"
    )]
    #[case(
        "[data.\"a\\u202eb\"]\nroot_dir = \"/data\"",
        "the name of [data.\"a\\u{202e}b\"]: it holds U+202E"
    )]
    #[case(
        "[db.\"a\\rb\"]\nengine = \"sqlite\"\npath = \"/tmp/x.db\"",
        "the name of [db.\"a\\rb\"]: it holds U+000D"
    )]
    #[case(
        "[s3.\"a\\u200bb\"]\naws_profile = \"dev\"\nregion = \"us-east-1\"",
        "the name of [s3.\"a\\u{200b}b\"]: it holds U+200B"
    )]
    fn a_section_name_is_shown_as_it_is_or_refused(#[case] content: &str, #[case] why: &str) {
        let message = configuration_error(Config::parse(content));
        assert!(message.contains(why), "{message}");
        assert!(!message.contains(char::is_control), "{message}");
    }

    /// `kurama db app.db` is the file of that name, so a section called that
    /// would never be read. `kurama api` looks for the section first.
    #[test]
    fn a_section_name_that_is_read_as_a_file_is_refused() {
        let sqlite = "engine = \"sqlite\"\npath = \"/tmp/x.db\"";
        let sources = "[[data.\"t.csv\".sources]]\nname = \"t\"\npath = \"/tmp/t.csv\"";
        for (section, command, name) in [
            (format!("[db.\"app.db\"]\n{sqlite}"), "db", "app.db"),
            (format!("[db.\"a/b\"]\n{sqlite}"), "db", "a/b"),
            (sources.to_owned(), "data", "t.csv"),
        ] {
            let message = configuration_error(Config::parse(&section));
            assert!(
                message.contains(&format!(
                    "the name of [{command}.\"{name}\"]: `kurama {command}` opens a file of that name"
                )),
                "{message}"
            );
        }
        for section in [
            format!("[db.\"app.csv\"]\n{sqlite}"),
            "[api.\"pets.yaml\"]\nbase_url = \"https://pets.example.com\"".to_owned(),
        ] {
            assert!(Config::parse(&section).is_ok(), "{section}");
        }
    }

    /// A workspace reads S3 through an `[s3.*]` section that has to exist.
    #[test]
    fn a_workspace_names_an_s3_source_that_exists() {
        let workspace = "[data.lake]\nroot_dir = \"/data\"\ns3_source = \"assets\"\n\n\
                         [[data.lake.sources]]\nname = \"orders\"\npath = \"s3://bucket/o.parquet\"\n";
        let assets = "[s3.assets]\naws_profile = \"dev\"\nregion = \"ap-northeast-1\"\n\n";

        assert!(Config::parse(&format!("{assets}{workspace}")).is_ok());
        let message = configuration_error(Config::parse(workspace));
        assert!(
            message.contains("[data.lake] unknown s3_source"),
            "{message}"
        );
    }

    #[tokio::test]
    #[serial_test::serial]
    async fn load_rejects_an_invalid_file() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "[aws.session_cache]\nduration = 899").unwrap();
        let _env = PathEnv::set(Some(file.path().to_str().unwrap()));
        let message = configuration_error(Config::load().await);
        assert!(message.contains("[aws.session_cache]"), "{message}");
    }
}
