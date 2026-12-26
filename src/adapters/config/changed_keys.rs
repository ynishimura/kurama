//! What a save of config.toml changes, each key on a line of its own under its whole
//! name: `+agent.allow_methods = ["GET","POST"]`. A diff of the text would not do: a
//! line that moves to another section is no change there, and a value can hold a line
//! break.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;
use toml_edit::Key;

use super::saved::Saved;

/// The keys of `sections` that differ between `before` and `after`. A literal
/// secret is redacted, and one that changes has its lines.
pub fn changed_keys(before: &mut Saved, after: &mut Saved, sections: &[String]) -> Vec<String> {
    let (was, is) = (keys_of(before, sections), keys_of(after, sections));
    before.redact();
    after.redact();
    let (shown_was, shown_is) = (keys_of(before, sections), keys_of(after, sections));
    let names: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
    let changed = names
        .into_iter()
        .filter(|name| was.get(*name) != is.get(*name));
    let lines = changed.flat_map(|name| {
        [('-', shown_was.get(name)), ('+', shown_is.get(name))]
            .map(|(sign, value)| value.map(|value| format!("{sign}{name} = {value}")))
    });
    lines.flatten().collect()
}

fn keys_of(saved: &Saved, sections: &[String]) -> BTreeMap<String, Json> {
    let mut keys = BTreeMap::new();
    for section in sections {
        if let Some(value) = saved.json_of(section) {
            add_keys(section.clone(), value, &mut keys);
        }
    }
    keys
}

fn add_keys(name: String, value: Json, keys: &mut BTreeMap<String, Json>) {
    match value {
        Json::Object(table) if !table.is_empty() => {
            for (key, value) in table {
                let name = format!("{name}.{}", Key::new(key).display_repr());
                add_keys(name, value, keys);
            }
        }
        value => {
            keys.insert(name, value);
        }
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
    fn a_secret_that_changes_is_named_and_not_shown() {
        let file = |token: &str| format!("[mcp]\ntoken = \"{token}\"\ntools = []\n");
        let lines = changed(&file("one"), &file("two"), &["mcp"]);
        assert_eq!(
            lines,
            ["-mcp.token = \"<redacted>\"", "+mcp.token = \"<redacted>\""]
        );
        // A pattern is a rule, though it looks like a user and a password.
        let after = "[agent]\ndeny_paths = [\"/v1/a:b@c\"]\n";
        assert_eq!(
            changed("", after, &["agent"]),
            ["+agent.deny_paths = [\"/v1/a:b@c\"]"]
        );
    }
}
