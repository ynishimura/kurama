//! Gathers the rows of the source tabs: what `kurama status` reads -- the
//! configuration and the token store -- and the files of the current
//! directory that `kurama api`, `kurama db` and `kurama data` open by their
//! path. An Auth or API tab with none of these lists the providers kurama can
//! set up. Nothing is called, and no file is opened.

use std::cell::LazyCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glob::{MatchOptions, Pattern};

use super::provider_offers::offer_rows;
use super::sources::{SourceList, SourceRow, Sources};
use crate::adapters::config::{Config, DbConnection, SpecSource};
use crate::adapters::openapi::expand_home;
use crate::adapters::token_store::create_token_store;
use crate::adapters::working_directory::{FoundFiles, WorkingDirectory, find_files};
use crate::domain::functions::found_file::{FoundKind, is_pattern};
use crate::domain::types::Timestamp;
use crate::shell::cli::commands::status::gather_auth_statuses;
use crate::shell::cli::commands::{data_contract, db_contract, s3_status};

/// The rows of every source tab. A configuration that cannot list a kind
/// leaves that tab with what was found: the AWS tab is still usable, and
/// `kurama config check` is where the reason is reported.
pub async fn load_sources(
    config: &Config,
    sessions: &HashMap<String, String>,
    now: Timestamp,
) -> Sources {
    let clients = config.auth_sources();
    let apis = config.api_profiles();
    let auth = gather_auth_statuses(&clients, create_token_store().as_ref(), now).await;
    let found = find_unnamed_files(config);
    let list = |rows: Vec<SourceRow>| SourceList {
        rows,
        ..SourceList::default()
    };
    let list_with = |mut rows: Vec<SourceRow>, found: &FoundFiles| {
        rows.extend(found.files.iter().map(SourceRow::from_found));
        SourceList {
            more: found.more,
            ..list(rows)
        }
    };
    let mut sources = Sources {
        api: list_with(
            apis.iter()
                .map(|api| {
                    let status = api.auth.as_ref().and_then(|name| auth.get(name));
                    SourceRow::from_api(api, status, now)
                })
                .collect(),
            &found.descriptions,
        ),
        auth: list(
            auth.values()
                .map(|status| SourceRow::from_auth(status, now))
                .collect(),
        ),
        db: list_with(
            db_contract::status_rows(config, None)
                .iter()
                .map(SourceRow::from_db)
                .collect(),
            &found.databases,
        ),
        data: list_with(
            data_contract::status_rows(config, None)
                .iter()
                .map(SourceRow::from_data)
                .collect(),
            &found.data,
        ),
        s3: list(
            s3_status::status_rows(config, None)
                .iter()
                .map(|row| {
                    SourceRow::from_s3(row, sessions.get(&row.aws_profile).map(String::as_str))
                })
                .collect(),
        ),
    };
    for (kind, list) in [("auth", &mut sources.auth), ("api", &mut sources.api)] {
        if list.rows.is_empty() {
            list.rows = offer_rows(kind);
        }
    }
    sources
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
                .filter_map(move |source| resolved_pattern(&root.join(&source.path)))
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
