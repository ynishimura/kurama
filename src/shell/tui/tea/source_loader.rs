//! Gathers the rows of the source tabs: what `kurama status` reads -- the
//! configuration and the token store -- and the files of the current
//! directory that `kurama db` and `kurama data` open by their path. Nothing
//! is called, and no file is opened.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::sources::{SourceList, SourceRow, Sources};
use crate::adapters::config::{Config, DbConnection};
use crate::adapters::token_store::create_token_store;
use crate::adapters::working_directory::{FoundFile, find_files};
use crate::domain::functions::found_file::FoundKind;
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
    let (databases, data_files) = unnamed_files(config, find_files());
    let list = |rows: Vec<SourceRow>| SourceList { rows, selected: 0 };
    Sources {
        api: list(
            apis.iter()
                .map(|api| {
                    let status = api.auth.as_ref().and_then(|name| auth.get(name));
                    SourceRow::from_api(api, status, now)
                })
                .collect(),
        ),
        auth: list(
            auth.values()
                .map(|status| SourceRow::from_auth(status, now))
                .collect(),
        ),
        db: list(
            db_contract::status_rows(config, None)
                .iter()
                .map(SourceRow::from_db)
                .chain(databases.iter().map(SourceRow::from_found))
                .collect(),
        ),
        data: list(
            data_contract::status_rows(config, None)
                .iter()
                .map(SourceRow::from_data)
                .chain(data_files.iter().map(SourceRow::from_found))
                .collect(),
        ),
        s3: list(
            s3_status::status_rows(config, None)
                .iter()
                .map(|row| {
                    SourceRow::from_s3(row, sessions.get(&row.aws_profile).map(String::as_str))
                })
                .collect(),
        ),
    }
}

/// The databases and the data files found here, without the ones a section
/// already names: those are listed under the section's name.
fn unnamed_files(config: &Config, found: Vec<FoundFile>) -> (Vec<FoundFile>, Vec<FoundFile>) {
    let configured = configured_files(config);
    found
        .into_iter()
        .filter(|file| !configured.contains(&file.path))
        .partition(|file| file.kind == FoundKind::Sqlite)
}

fn configured_files(config: &Config) -> HashSet<PathBuf> {
    let databases = config
        .db_connections()
        .filter_map(|(_, connection)| match connection {
            DbConnection::Sqlite(database) => Some(database.path.clone()),
            DbConnection::Server(_) => None,
        });
    let data = config.data.values().flat_map(|workspace| {
        let root = Path::new(workspace.root_dir.as_deref().unwrap_or_default());
        workspace
            .sources
            .iter()
            .map(|source| root.join(&source.path))
    });
    // A glob, an s3:// URI and a file that is gone resolve to nothing.
    databases
        .chain(data)
        .filter_map(|path| path.canonicalize().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::found_file::found_kind;

    #[test]
    fn a_file_a_section_names_is_not_listed_as_found_too() {
        let directory = tempfile::tempdir().unwrap();
        // The temporary directory of macOS is behind a symbolic link.
        let root = directory.path().canonicalize().unwrap();
        let names = ["app.db", "other.db", "a.csv", "b.csv", "c.csv"];
        let found = names.map(|name| {
            std::fs::write(root.join(name), "").unwrap();
            FoundFile {
                name: name.into(),
                path: root.join(name),
                size: 0,
                kind: found_kind(name).unwrap(),
            }
        });
        let config = Config::parse(&format!(
            "[db.app]\nengine = 'sqlite'\npath = '{at}/app.db'\n\
             [data.here]\nroot_dir = '{at}'\n\
             [[data.here.sources]]\nname = 'a'\npath = 'a.csv'\n\
             [[data.here.sources]]\nname = 'b'\npath = '{at}/b.csv'\n\
             [[data.here.sources]]\nname = 'gone'\npath = 'gone.csv'\n",
            at = directory.path().display(),
        ))
        .unwrap();
        let listed =
            |files: Vec<FoundFile>| files.into_iter().map(|file| file.name).collect::<Vec<_>>();

        let (databases, data) = unnamed_files(&config, found.to_vec());
        assert_eq!(listed(databases), ["other.db"]);
        assert_eq!(listed(data), ["c.csv"]);
        let (databases, data) = unnamed_files(&Config::default(), found.to_vec());
        assert_eq!(listed(databases), ["app.db", "other.db"]);
        assert_eq!(listed(data), ["a.csv", "b.csv", "c.csv"]);
    }
}
