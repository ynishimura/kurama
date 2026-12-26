//! Reads what the command palette lists and ranks from the files kurama
//! already keeps: the descriptions, the explorer's history and the audit log.
//! Nothing is fetched, and nothing is written.

use super::palette::{MAX_ITEMS, PaletteFiles, PaletteItem};
use super::palette_items::PaletteTarget;
use super::rows::{Kind, RowId};
use crate::adapters::audit_log::{audit_file, read_log};
use crate::adapters::config::Config;
use crate::adapters::openapi::read_offline_spec;
use crate::adapters::request_history::{history_file, read_history};
use crate::domain::functions::found_file::{is_data_path, is_description_path, is_sqlite_path};
use crate::domain::types::Timestamp;
use crate::domain::types::audit::AuditEntry;
use crate::domain::types::request_history::HistoryEntry;
use crate::shell::tui::explorer::history::listed;

/// What was used before this run, at most.
const MAX_USED: usize = 20;
/// Requests of one API among it: the history has one time for the whole file.
const MAX_USED_OF_AN_API: usize = 3;

/// The operations of every `[api.*]` description already on disk (a file, or
/// a URL's cached copy however old), the explorer's history of each, at most
/// `MAX_ITEMS`, and what a person used last.
pub fn read_palette_files(config: &Config) -> PaletteFiles {
    let mut items = Vec::new();
    let mut used: Vec<(Timestamp, PaletteTarget)> = audited_calls(config)
        .iter()
        .filter_map(|entry| Some((entry.time, audited_place(entry)?)))
        .collect();
    for api in config.api_profiles() {
        if let Ok(path) = history_file(&api.name) {
            let explore = |entry| PaletteTarget::Explore {
                api: api.name.clone(),
                entry,
            };
            let entries = read_history(&path).unwrap_or_default();
            if let Ok(changed) = path.metadata().and_then(|file| file.modified()) {
                let last = entries.iter().rev().take(MAX_USED_OF_AN_API);
                used.extend(last.map(|entry| (changed.into(), explore(entry.clone()))));
            }
            for entry in listed(&entries) {
                let mut detail = api.name.clone();
                for (name, value) in &entry.params {
                    detail.push_str(&format!("  {name}={value}"));
                }
                let name = entry.name.as_ref().unwrap_or(&entry.operation).clone();
                let form = explore(entry);
                items.push(PaletteItem::new("history", "", &name, &detail, form));
            }
        }
        let Some(spec) = api.spec.as_ref().and_then(read_offline_spec) else {
            continue;
        };
        for operation in &spec.operations {
            let form = PaletteTarget::Explore {
                api: api.name.clone(),
                entry: HistoryEntry {
                    operation: operation.id.clone(),
                    params: Vec::new(),
                    name: None,
                },
            };
            let detail = format!("{}  {}", api.name, operation.label());
            items.push(PaletteItem::new("op", "", &operation.id, &detail, form));
        }
    }
    items.truncate(MAX_ITEMS);
    PaletteFiles {
        items,
        used: newest_first(used),
    }
}

/// The audit log while it records a person's calls: one that was turned off
/// is not looked back into.
fn audited_calls(config: &Config) -> Vec<AuditEntry> {
    if config.audit.enabled != Some(true) {
        return Vec::new();
    }
    audit_file()
        .and_then(|file| Ok(read_log(&file)?.entries))
        .unwrap_or_default()
}

/// Where a person's audited call was made. An agent's calls are not what the
/// person at the screen used.
fn audited_place(entry: &AuditEntry) -> Option<PaletteTarget> {
    if entry.agent {
        return None;
    }
    let target = &entry.target;
    let (kind, is_path) = match entry.command.as_str() {
        "exec" | "env" => (Kind::Aws, false),
        "token" => (Kind::Auth, false),
        "s3" => (Kind::S3, false),
        "api" => (Kind::Api, is_description_path(target)),
        "db" => (Kind::Db, is_sqlite_path(target)),
        "data" => (Kind::Data, is_data_path(target)),
        _ => return None,
    };
    // A file of the current directory is listed with the `./`.
    let here = if is_path && !target.contains('/') {
        "./"
    } else {
        ""
    };
    let row = RowId::new(kind, &format!("{here}{target}"));
    Some(PaletteTarget::Show(row))
}

fn newest_first(mut used: Vec<(Timestamp, PaletteTarget)>) -> Vec<PaletteTarget> {
    used.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut newest = Vec::new();
    for (_, target) in used {
        if newest.len() == MAX_USED {
            break;
        }
        if !newest.contains(&target) {
            newest.push(target);
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::TimeDelta;

    fn call(command: &str, target: &str) -> AuditEntry {
        serde_json::from_value(serde_json::json!({
            "time": "2026-12-01T00:00:00Z",
            "command": command,
            "target": target,
            "agent": false,
            "duration_ms": 1,
        }))
        .unwrap()
    }

    fn row(kind: Kind, name: &str) -> PaletteTarget {
        PaletteTarget::Show(RowId::new(kind, name))
    }

    #[test]
    fn an_audited_call_names_the_row_it_was_made_from() {
        for (command, target, place) in [
            ("exec", "dev", Some(row(Kind::Aws, "dev"))),
            ("token", "github", Some(row(Kind::Auth, "github"))),
            ("s3", "assets", Some(row(Kind::S3, "assets"))),
            ("api", "github", Some(row(Kind::Api, "github"))),
            ("db", "app", Some(row(Kind::Db, "app"))),
            ("db", "./app.sqlite", Some(row(Kind::Db, "./app.sqlite"))),
            ("db", "app.sqlite", Some(row(Kind::Db, "./app.sqlite"))),
            (
                "api",
                "openapi.yaml",
                Some(row(Kind::Api, "./openapi.yaml")),
            ),
            ("data", "orders.csv", Some(row(Kind::Data, "./orders.csv"))),
            ("data", "lake", Some(row(Kind::Data, "lake"))),
            ("mcp", "github", None),
        ] {
            assert_eq!(audited_place(&call(command, target)), place, "{command}");
        }
        let mut agent = call("exec", "dev");
        agent.agent = true;
        assert_eq!(audited_place(&agent), None);
    }

    #[test]
    fn what_was_used_is_newest_first_once_each_and_bounded() {
        let at = |minutes| Timestamp::UNIX_EPOCH + TimeDelta::minutes(minutes);
        let used = newest_first(vec![
            (at(1), row(Kind::Db, "app")),
            (at(3), row(Kind::Api, "github")),
            (at(2), row(Kind::Db, "app")),
        ]);
        assert_eq!(used, [row(Kind::Api, "github"), row(Kind::Db, "app")]);
        let many = (0..100).map(|n| (at(n), row(Kind::Db, &n.to_string())));
        assert_eq!(newest_first(many.collect()).len(), MAX_USED);
    }
}
