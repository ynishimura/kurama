//! `[agent]` and `[api.<name>.agent]`: what an agent's run may do without a person.
//!
//! ```toml
//! [agent]
//! allow_methods = ["GET", "HEAD"]   # the default
//! allow_paths = []                  # empty: every path
//! deny_paths = ["/admin*"]
//! exec_readonly = true              # the default: exec and env attach ReadOnlyAccess, console asks
//!
//! [api.github.agent]                # each key named replaces the [agent] one
//! allow_methods = ["GET", "POST"]
//! ```

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use toml_edit::Key;

use super::{Config, default_true};
use crate::domain::functions::agent_policy::{AgentPolicy, DEFAULT_ALLOW_METHODS, check_rules};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
    #[serde(default = "default_methods")]
    pub allow_methods: Vec<String>,
    #[serde(default)]
    pub allow_paths: Vec<String>,
    #[serde(default)]
    pub deny_paths: Vec<String>,
    #[serde(default = "default_true")]
    pub exec_readonly: bool,
    #[serde(default)]
    pub step_functions: Option<crate::domain::functions::step_functions::Policy>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            allow_methods: default_methods(),
            allow_paths: Vec::new(),
            deny_paths: Vec::new(),
            exec_readonly: true,
            step_functions: None,
        }
    }
}

fn default_methods() -> Vec<String> {
    DEFAULT_ALLOW_METHODS.map(str::to_owned).to_vec()
}

/// `[api.<name>.agent]`: a key it names replaces the `[agent]` one for
/// this API only.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiAgentToml {
    #[serde(default)]
    pub allow_methods: Option<Vec<String>>,
    #[serde(default)]
    pub allow_paths: Option<Vec<String>>,
    #[serde(default)]
    pub deny_paths: Option<Vec<String>>,
}

impl AgentConfig {
    pub fn validate(&self) -> Result<(), String> {
        check_rules(
            &self.allow_methods,
            &[self.allow_paths.as_slice(), &self.deny_paths].concat(),
        )
    }

    /// The rules a request to an API is held to: `[agent]`, with the keys
    /// `[api.<name>.agent]` names replaced.
    pub fn policy_for(&self, api: Option<&ApiAgentToml>) -> AgentPolicy {
        let api = api.cloned().unwrap_or_default();
        AgentPolicy {
            allow_methods: api
                .allow_methods
                .unwrap_or_else(|| self.allow_methods.clone())
                .iter()
                .map(|method| method.to_ascii_uppercase())
                .collect(),
            allow_paths: api.allow_paths.unwrap_or_else(|| self.allow_paths.clone()),
            deny_paths: api.deny_paths.unwrap_or_else(|| self.deny_paths.clone()),
        }
    }
}

impl ApiAgentToml {
    pub fn validate(&self) -> Result<(), String> {
        let patterns = [
            self.allow_paths.as_deref().unwrap_or_default(),
            self.deny_paths.as_deref().unwrap_or_default(),
        ]
        .concat();
        check_rules(self.allow_methods.as_deref().unwrap_or_default(), &patterns)
            .map_err(|error| format!("agent: {error}"))
    }
}

/// The sections where `after` has other rules for agents than `before`: what a run
/// may do without a person, which notes it reads, what a client of `kurama mcp`
/// reaches and what is logged of it. Rules that are gone and rules that only tighten count.
/// So does who gets a question to an AI: it can be a program, which the person then runs.
pub fn changed_rules(before: &Config, after: &Config) -> Vec<String> {
    let mut changed = Vec::new();
    for (name, differs) in [
        ("agent", before.agent != after.agent),
        ("audit", before.audit != after.audit),
        ("mcp", before.mcp != after.mcp),
        ("obsidian", before.obsidian != after.obsidian),
        ("tui", before.tui.ask != after.tui.ask),
    ] {
        if differs {
            changed.push(name.to_owned());
        }
    }
    let apis: BTreeSet<&String> = before.api.keys().chain(after.api.keys()).collect();
    for name in apis {
        // All of it: with another `base_url` the same rules hold for another host.
        let (was, is) = (before.api.get(name), after.api.get(name));
        let has_rules = [was, is]
            .into_iter()
            .flatten()
            .any(|api| api.agent.is_some());
        if has_rules && was != is {
            changed.push(format!("api.{}", Key::new(name).display_repr()));
        }
    }
    for (name, database) in &after.db {
        if database.allow_write && !before.db.get(name).is_some_and(|db| db.allow_write) {
            changed.push(format!("db.{}", Key::new(name).display_repr()));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::changed_rules;
    use crate::adapters::config::Config;

    #[test]
    fn only_what_an_agent_may_do_alone_is_a_changed_rule() {
        const FILE: &str = "[api.a]\nbase_url = \"https://a.example\"\n\n\
                            [api.a.agent]\ndeny_paths = [\"/admin\"]\n\n\
                            [api.b]\nbase_url = \"https://b.example\"\n\n\
                            [db.r]\nengine = \"sqlite\"\npath = \"/r.db\"\n\n\
                            [db.w]\nengine = \"sqlite\"\npath = \"/w.db\"\nallow_write = true\n";
        let changed = |before: &str, after: &str| {
            let read = |text| Config::parse(text).unwrap();
            changed_rules(&read(before), &read(after))
        };
        let replaced = |from: &str, to: &str| {
            assert!(FILE.contains(from), "{from}");
            changed(FILE, &FILE.replace(from, to))
        };
        for (from, to) in [
            ("https://b.example", "https://c.example"),
            ("/r.db", "/x.db"),
            ("allow_write = true", "allow_write = false"),
        ] {
            assert!(replaced(from, to).is_empty(), "{from}");
        }
        assert_eq!(replaced("/admin", "/root"), ["api.a"]);
        assert_eq!(replaced("https://a.", "https://c."), ["api.a"]);
        assert_eq!(
            replaced("[api.a.agent]\ndeny_paths = [\"/admin\"]", ""),
            ["api.a"]
        );
        assert_eq!(
            replaced("\"/r.db\"", "\"/r.db\"\nallow_write = true"),
            ["db.r"]
        );
        assert_eq!(
            changed("", &format!("[agent]\nexec_readonly = false\n\n{FILE}")),
            ["agent", "api.a", "db.w"]
        );
        assert_eq!(changed("", "[audit]\nenabled = false\n"), ["audit"]);
        assert_eq!(changed("", "[mcp]\napis = []\n"), ["mcp"]);
        let notes = "[obsidian]\nvault = \"v\"\nallow_paths = [\"Wiki/\"]\n";
        let more = notes.replace("Wiki", "Private");
        assert_eq!(changed(notes, &more), ["obsidian"]);
        assert_eq!(changed("", "[tui]\nask = [\"sh\"]\n"), ["tui"]);
        assert!(changed("", "[tui]\nmouse = false\n").is_empty());
        // The keys as the defaults have them.
        assert!(changed("", "[agent]\nallow_methods = [\"GET\", \"HEAD\"]\n").is_empty());
        assert!(!changed("", "[agent.step_functions]\nuid = 1\nprofile = \"dev\"\nrole_arn = \"arn:aws:iam::123456789012:role/Dev\"\nstate_machine_arn = \"arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders\"\n").is_empty());
    }

    #[test]
    fn without_a_section_an_agent_may_get_and_head_anything_and_exec_read_only() {
        let config = Config::parse("").unwrap();
        let policy = config.agent.policy_for(None);
        assert_eq!(policy.allow_methods, ["GET", "HEAD"]);
        assert!(policy.allow_paths.is_empty() && policy.deny_paths.is_empty());
        assert!(config.agent.exec_readonly);
    }

    #[test]
    fn an_api_section_replaces_only_the_keys_it_names() {
        let config = Config::parse(
            "[agent]\nallow_methods = [\"get\"]\ndeny_paths = [\"/admin*\"]\n\n\
             [api.pets]\nbase_url = \"https://pets.example\"\n\n\
             [api.pets.agent]\nallow_methods = [\"GET\", \"post\"]\n",
        )
        .unwrap();
        let widened = config.agent.policy_for(config.api["pets"].agent.as_ref());
        assert_eq!(widened.allow_methods, ["GET", "POST"]);
        assert_eq!(widened.deny_paths, ["/admin*"]);
        let global = config.agent.policy_for(None);
        assert_eq!(global.allow_methods, ["GET"]);
    }

    #[test]
    fn an_unknown_method_or_a_relative_pattern_is_a_configuration_error_naming_the_section() {
        let error = Config::parse("[agent]\nallow_methods = [\"FETCH\"]\n").unwrap_err();
        assert!(format!("{error:#}").contains("[agent] allow_methods names \"FETCH\""));
        let error = Config::parse(
            "[api.pets]\nbase_url = \"https://pets.example\"\n\n[api.pets.agent]\ndeny_paths = [\"admin\"]\n",
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("[api.pets] agent: a path pattern starts with /"),
            "{error:#}"
        );
    }
}
