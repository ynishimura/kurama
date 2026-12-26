//! What a save of config.toml changes, each key on a line of its own under its whole
//! name: `+agent.allow_methods = ["GET","POST"]`. A person who is shown a few lines
//! only sees which section a key is in, and a value cannot look like another key.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;
use toml_edit::Key;

use super::saved::Saved;

/// Which group of lines a key is in, and its name.
type Place = (u8, String);

/// The keys of `sections` that differ between `before` and `after`. The rules for
/// agents are first, those for every API before all. A literal secret is redacted,
/// and one that changes has its lines.
pub fn changed_keys(before: &mut Saved, after: &mut Saved, sections: &[String]) -> Vec<String> {
    let (was, is) = (keys_of(before, sections), keys_of(after, sections));
    before.redact();
    after.redact();
    let (shown_was, shown_is) = (keys_of(before, sections), keys_of(after, sections));
    let places: BTreeSet<&Place> = was.keys().chain(is.keys()).collect();
    let changed = places.into_iter().filter(|at| was.get(at) != is.get(at));
    let lines = changed.flat_map(|at| {
        [('-', shown_was.get(at)), ('+', shown_is.get(at))].map(|(sign, value)| {
            let name = &at.1;
            value.map(|value| format!("{sign}{name} = {value}"))
        })
    });
    lines.flatten().collect()
}

fn keys_of(saved: &Saved, sections: &[String]) -> BTreeMap<Place, Json> {
    let mut keys = BTreeMap::new();
    for section in sections {
        if let Some(value) = saved.json_of(section) {
            add_keys(section.clone(), value, &mut keys);
        }
    }
    keys
}

fn add_keys(name: String, value: Json, keys: &mut BTreeMap<Place, Json>) {
    match value {
        Json::Object(table) if !table.is_empty() => {
            for (key, value) in table {
                let name = format!("{name}.{}", Key::new(key).display_repr());
                add_keys(name, value, keys);
            }
        }
        value => {
            keys.insert((rank(&name), name), value);
        }
    }
}

fn rank(name: &str) -> u8 {
    let keys = Key::parse(name).unwrap_or_default();
    let keys: Vec<&str> = keys.iter().map(Key::get).collect();
    match keys[..] {
        ["agent", ..] => 0,
        ["audit" | "mcp", ..] | ["db", _, "allow_write"] => 1,
        ["api", _, "agent", ..] => 2,
        _ => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(before: &str, after: &str, sections: &[&str]) -> Vec<String> {
        let [mut before, mut after] = [before, after].map(|text| Saved::parse(text).unwrap());
        let sections: Vec<String> = sections.iter().map(|name| (*name).to_owned()).collect();
        changed_keys(&mut before, &mut after, &sections)
    }

    #[test]
    fn a_value_that_moves_to_another_section_is_two_changes() {
        let file = |every: &str, one: &str| {
            format!(
                "[agent]\nallow_methods = {every} # c\n[api.a.agent]\nallow_methods = [\n{one}]\n"
            )
        };
        let lines = changed(
            &file("[\"GET\"]", "\"POST\""),
            &file("[\"POST\"]", "\"GET\""),
            &["agent", "api.a"],
        );
        assert_eq!(
            lines,
            [
                "-agent.allow_methods = [\"GET\"]",
                "+agent.allow_methods = [\"POST\"]",
                "-api.a.agent.allow_methods = [\"POST\"]",
                "+api.a.agent.allow_methods = [\"GET\"]",
            ]
        );
    }

    #[test]
    fn a_line_break_in_a_value_makes_no_line_and_a_name_is_quoted() {
        let after = "[agent]\nallow_paths = [\"\"\"/a\n[audit]\nenabled = true\"\"\"]\n\
                     [api.\"b.agent.c\".agent]\n";
        assert_eq!(
            changed("", after, &["agent", "api.\"b.agent.c\""]),
            [
                "+agent.allow_paths = [\"/a\\n[audit]\\nenabled = true\"]",
                "+api.\"b.agent.c\".agent = {}",
            ]
        );
    }

    #[test]
    fn the_rules_are_before_everything_else_a_section_has() {
        let after = "[api.a]\nbase_url = \"https://a\"\n[api.a.agent]\ndeny_paths = []\n\
                     [audit]\nenabled = false\n[mcp]\napis = [\"a\"]\n[agent]\nexec_readonly = false\n\
                     [db.p]\nengine = \"sqlite\"\nallow_write = true\n";
        assert_eq!(
            changed("", after, &["agent", "audit", "mcp", "api.a", "db.p"]),
            [
                "+agent.exec_readonly = false",
                "+audit.enabled = false",
                "+db.p.allow_write = true",
                "+mcp.apis = [\"a\"]",
                "+api.a.agent.deny_paths = []",
                "+api.a.base_url = \"https://a\"",
                "+db.p.engine = \"sqlite\"",
            ]
        );
    }

    #[test]
    fn a_secret_that_changes_is_named_and_not_shown() {
        let file = |token: &str| format!("[mcp]\ntoken = \"{token}\"\ntools = []\n");
        let lines = changed(&file("one"), &file("two"), &["mcp"]);
        assert_eq!(
            lines,
            ["-mcp.token = \"<redacted>\"", "+mcp.token = \"<redacted>\""]
        );
    }
}
