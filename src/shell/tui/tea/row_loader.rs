//! Gathers the rows of the home screen: what `kurama status` reads -- the
//! profiles, the configuration, the session cache and the token store -- and
//! the files of the current directory that `kurama api`, `kurama db` and
//! `kurama data` open by their path. After them comes what can be connected.
//! Nothing is called, and no file is opened.

use std::cell::LazyCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use glob::{MatchOptions, Pattern};

use super::connect_rows::{claude_code_row, connect_rows};
use super::home_list::LoadedRows;
use super::rows::{HomeRow, Kind};
use crate::adapters::config::{Config, DbConnection, SpecSource};
use crate::adapters::data_inputs::path_in;
use crate::adapters::openapi::expand_home;
use crate::adapters::profile::list_profiles;
use crate::adapters::token_store::create_token_store;
use crate::adapters::working_directory::{WorkingDirectory, find_files};
use crate::domain::functions::auth_status::AuthStatus;
use crate::domain::functions::found_file::{FoundKind, is_pattern};
use crate::domain::functions::profile_status::ProfileStatus;
use crate::domain::types::Timestamp;
use crate::shell::cli::commands::agent_install::claude_code_lacks_the_skill;
use crate::shell::cli::commands::status::{gather_auth_statuses, gather_profile_statuses};
use crate::shell::cli::commands::{data_contract, db_contract, s3_status};
use crate::shell::tui::failure::describe;

/// What the rows are made of besides the configuration.
#[derive(Default)]
pub struct Facts {
    pub profiles: Vec<ProfileStatus>,
    pub sources: BTreeMap<String, AuthStatus>,
    pub found: WorkingDirectory,
    /// Claude Code is used on this machine and does not have kurama's Skill.
    pub claude_code_lacks_the_skill: bool,
}

/// `profiles` are the ones that were read last: they stay as they are while
/// the AWS files cannot be read.
pub async fn load_rows(
    config: &Config,
    profiles: &mut Vec<ProfileStatus>,
    now: Timestamp,
) -> LoadedRows {
    let profiles_failed = match read_profiles(config, now).await {
        Ok(read) => {
            *profiles = read;
            None
        }
        Err(error) => Some(describe(&error)),
    };
    let (sources, store) = (config.auth_sources(), create_token_store());
    let facts = Facts {
        profiles: profiles.clone(),
        sources: gather_auth_statuses(&sources, store.as_ref(), now).await,
        found: find_unnamed_files(config),
        claude_code_lacks_the_skill: claude_code_lacks_the_skill(),
    };
    LoadedRows {
        profiles_failed,
        ..build_rows(config, &facts, now)
    }
}

/// Every row, in the order of the list: what there is, one kind after the
/// other, the files found here, and what can be connected. A configuration
/// that cannot list a kind leaves it out: the rest is still usable, and
/// `kurama config check` is where the reason is reported.
pub fn build_rows(config: &Config, facts: &Facts, now: Timestamp) -> LoadedRows {
    let profiles = facts.profiles.iter();
    let mut rows: Vec<HomeRow> = profiles
        .map(|status| HomeRow::from_profile(status, now))
        .collect();
    let apis = config.api_profiles();
    rows.extend(apis.iter().map(|api| {
        let source = api.auth.as_ref().and_then(|name| facts.sources.get(name));
        HomeRow::from_api(api, source, now)
    }));
    rows.extend(facts.sources.values().map(|source| {
        let is_login_of_an_api = apis
            .iter()
            .any(|api| api.auth.as_ref() == Some(&source.name));
        HomeRow::from_auth(source, is_login_of_an_api, now)
    }));
    let databases = db_contract::status_rows(config, None);
    rows.extend(databases.iter().map(HomeRow::from_db));
    let workspaces = data_contract::status_rows(config, None);
    rows.extend(workspaces.iter().map(HomeRow::from_data));
    let connections = s3_status::status_rows(config, None);
    rows.extend(connections.iter().map(|connection| {
        let is_its = |profile: &&ProfileStatus| profile.name == connection.aws_profile;
        HomeRow::from_s3(connection, facts.profiles.iter().find(is_its), now)
    }));

    let mut more = Vec::new();
    for (kind, found) in [
        (Kind::Api, &facts.found.descriptions),
        (Kind::Db, &facts.found.databases),
        (Kind::Data, &facts.found.data),
    ] {
        rows.extend(found.files.iter().map(HomeRow::from_found));
        more.extend(found.more.then_some(kind));
    }
    let connected: Vec<_> = apis
        .iter()
        .map(|api| (api.name.as_str(), api.base_url.to_string()))
        .collect();
    let has_aws_profile = !facts.profiles.is_empty();
    if facts.claude_code_lacks_the_skill && (has_aws_profile || !connected.is_empty()) {
        rows.push(claude_code_row());
    }
    rows.extend(connect_rows(has_aws_profile, &connected));
    LoadedRows {
        rows,
        more,
        profiles_failed: None,
    }
}

/// The profiles by name, with the session state of `kurama status`.
async fn read_profiles(config: &Config, now: Timestamp) -> Result<Vec<ProfileStatus>> {
    let mut profiles =
        list_profiles(config).map_err(|error| error.context("Failed to load profiles"))?;
    profiles.sort_by(|a, b| a.name().cmp(b.name()));
    Ok(gather_profile_statuses(&profiles, config, now).await)
}

/// The files found here without the ones a section already reads: those are
/// listed under the section's name.
fn find_unnamed_files(config: &Config) -> WorkingDirectory {
    // Not before a file asks for it: the configured paths may be on a disk
    // that is slow to answer.
    let configured = LazyCell::new(|| ConfiguredFiles::of(config));
    // A build without DuckDB opens none of the data files.
    let opens = |kind| !matches!(kind, FoundKind::Data(_)) || cfg!(feature = "analytics");
    find_files(|kind, path| !opens(kind) || configured.contains(kind, path))
}

/// What the `[api.*]`, `[db.*]` and `[data.*]` sections read, as patterns.
struct ConfiguredFiles {
    databases: Vec<Pattern>,
    data: Vec<Pattern>,
    descriptions: Vec<Pattern>,
}

impl ConfiguredFiles {
    fn of(config: &Config) -> Self {
        let databases = config
            .db_connections()
            .filter_map(|(_, connection)| match connection {
                DbConnection::Sqlite(database) => resolved_pattern(Path::new(&database.path)),
                DbConnection::Server(_) => None,
            });
        let data = config.data.values().flat_map(|workspace| {
            let root = Path::new(workspace.root_dir.as_deref().unwrap_or_default());
            workspace
                .sources
                .iter()
                .filter_map(move |source| resolved_pattern(&path_in(root, &source.path)))
        });
        let descriptions = config.api_profiles().into_iter().filter_map(|api| {
            let SpecSource::File(path) = api.spec?.source else {
                return None;
            };
            resolved_pattern(&expand_home(&path).ok()?)
        });
        Self {
            databases: databases.collect(),
            data: data.collect(),
            descriptions: descriptions.collect(),
        }
    }

    fn contains(&self, kind: FoundKind, path: &Path) -> bool {
        match kind {
            FoundKind::Sqlite => &self.databases,
            FoundKind::Data(_) => &self.data,
            FoundKind::Description => &self.descriptions,
        }
        .iter()
        .any(|pattern| pattern.matches_path_with(path, WHOLE_COMPONENTS))
    }
}

/// As `kurama data` reads a source's pattern: `*` stays in its directory.
const WHOLE_COMPONENTS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

/// `path` with the symbolic links of its fixed part resolved, as the found
/// files have theirs. An `s3://` URI and a file that is gone have none.
fn resolved_pattern(path: &Path) -> Option<Pattern> {
    let is_fixed = |part: &std::path::Component| !is_pattern(&part.as_os_str().to_string_lossy());
    let (fixed, rest) = match path.canonicalize() {
        Ok(file) => (file, Path::new("")),
        Err(_) => {
            let fixed: PathBuf = path.components().take_while(is_fixed).collect();
            let rest = path.strip_prefix(&fixed).ok()?;
            (fixed.canonicalize().ok()?, rest)
        }
    };
    let mut pattern = PathBuf::from(Pattern::escape(fixed.to_str()?));
    pattern.extend(rest);
    Pattern::new(pattern.to_str()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::found_file::found_kind;
    use crate::shell::tui::testing::fixtures::now;

    /// It has nothing to read with before that.
    #[test]
    fn claude_code_is_offered_once_something_is_connected() {
        let offered = |config: &str, claude_code_lacks_the_skill| {
            let facts = Facts {
                claude_code_lacks_the_skill,
                ..Facts::default()
            };
            let rows = build_rows(&Config::parse(config).unwrap(), &facts, now()).rows;
            rows.iter().any(|row| row.id.kind == Kind::App)
        };
        let api = "[api.pets]\nbase_url = 'https://pets.example'\n";
        assert!(offered(api, true));
        assert!(!offered(api, false));
        assert!(!offered("", true));
    }

    #[test]
    fn a_file_a_section_reads_is_known_as_its_kind() {
        let directory = tempfile::tempdir().unwrap();
        // The temporary directory of macOS is behind a symbolic link.
        let root = directory.path().canonicalize().unwrap();
        for name in ["app.db", "a.csv", "b.csv", "openapi.yaml"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        let config = Config::parse(&format!(
            "[db.app]\nengine = 'sqlite'\npath = '{at}/app.db'\n\
             [data.here]\nroot_dir = '{at}'\n\
             [[data.here.sources]]\nname = 'a'\npath = 'a.csv'\n\
             [[data.here.sources]]\nname = 'b'\npath = '{at}/b.csv'\n\
             [[data.here.sources]]\nname = 'logs'\npath = 'log-*.jsonl'\n\
             [[data.here.sources]]\nname = 'all'\npath = 'export*'\nformat = 'csv'\n\
             [[data.here.sources]]\nname = 'gone'\npath = 'gone.csv'\n\
             [api.pets]\nbase_url = 'https://pets.example'\nopenapi = '{at}/openapi.yaml'\n",
            at = directory.path().display(),
        ))
        .unwrap();
        let known = |config: &Config, name: &str| {
            ConfiguredFiles::of(config).contains(found_kind(name).unwrap(), &root.join(name))
        };

        for name in [
            "app.db",
            "a.csv",
            "b.csv",
            "log-1.jsonl",
            "export.csv",
            "openapi.yaml",
        ] {
            assert!(known(&config, name), "{name}");
            assert!(!known(&Config::default(), name), "{name}");
        }
        // The last is a database: the workspace reads it as CSV, if at all.
        for name in [
            "other.db",
            "c.csv",
            "events.jsonl",
            "swagger.json",
            "export.db",
        ] {
            assert!(!known(&config, name), "{name}");
        }
    }
}
