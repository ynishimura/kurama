//! Reads what the command palette lists and ranks from the files kurama
//! already keeps: the descriptions, the explorer's history and the audit log.
//! Nothing is fetched, and nothing is written.

use super::palette::{MAX_ITEMS, PaletteFiles, PaletteItem};
use super::palette_items::{PaletteTarget, Place};
use super::sources::Tab;
use crate::adapters::audit_log::{audit_file, read_entries};
use crate::adapters::config::Config;
use crate::adapters::openapi::read_offline_spec;
use crate::adapters::request_history::{history_file, read_history};
use crate::domain::functions::found_file::is_description_path;
use crate::domain::types::Timestamp;
use crate::domain::types::audit::AuditEntry;
use crate::domain::types::request_history::HistoryEntry;
use crate::shell::cli::commands::data_command::is_input;
use crate::shell::cli::commands::db_command::is_sqlite_file;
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
        .and_then(|file| Ok(read_entries(&file)?))
        .unwrap_or_default()
}

/// Where a person's audited call was made. An agent's calls are not what the
/// person at the screen used.
fn audited_place(entry: &AuditEntry) -> Option<PaletteTarget> {
    if entry.agent {
        return None;
    }
    let target = &entry.target;
    let (tab, is_path) = match entry.command.as_str() {
        "exec" => return Some(PaletteTarget::Show(Place::Profile(target.clone()))),
        "api" => (Tab::Api, is_description_path(target)),
        "db" => (Tab::Db, is_sqlite_file(target)),
        "data" => (Tab::Data, is_input(target)),
        _ => return None,
    };
    // A file of the current directory is listed with the `./`.
    let name = if is_path && !target.contains('/') {
        format!("./{target}")
    } else {
        target.clone()
    };
    Some(PaletteTarget::Show(Place::Row { tab, name }))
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

    fn row(tab: Tab, name: &str) -> PaletteTarget {
        PaletteTarget::Show(Place::Row {
            tab,
            name: name.into(),
        })
    }

    #[test]
    fn an_audited_call_names_the_row_it_was_made_from() {
        for (command, target, place) in [
            (
                "exec",
                "dev",
                Some(PaletteTarget::Show(Place::Profile("dev".into()))),
            ),
            ("api", "github", Some(row(Tab::Api, "github"))),
            ("db", "app", Some(row(Tab::Db, "app"))),
            ("db", "./app.sqlite", Some(row(Tab::Db, "./app.sqlite"))),
            ("db", "app.sqlite", Some(row(Tab::Db, "./app.sqlite"))),
            ("api", "openapi.yaml", Some(row(Tab::Api, "./openapi.yaml"))),
            ("data", "orders.csv", Some(row(Tab::Data, "./orders.csv"))),
            ("data", "lake", Some(row(Tab::Data, "lake"))),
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
            (at(1), row(Tab::Db, "app")),
            (at(3), row(Tab::Api, "github")),
            (at(2), row(Tab::Db, "app")),
        ]);
        assert_eq!(used, [row(Tab::Api, "github"), row(Tab::Db, "app")]);
        let many = (0..100).map(|n| (at(n), row(Tab::Db, &n.to_string())));
        assert_eq!(newest_first(many.collect()).len(), MAX_USED);
    }
}
