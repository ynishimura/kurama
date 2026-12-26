//! `kurama agent [TOPIC]`: the guide for agents and scripts, embedded from
//! `docs/agents/kurama/` so it always describes the installed binary;
//! `--skill` prints the Agent Skill (`docs/agents/SKILL.md`) that points at
//! it. Neither reads configuration: an agent runs `agent` to write or fix
//! `config.toml`.

use clap::builder::{PossibleValue, PossibleValuesParser, TypedValueParser};
use serde_json::{Value, json};

use crate::shell::cli::client::ClientKind;

/// What `kurama agent` prints: short enough to be read whole, an example for
/// each task and the list of the topics.
const START: &str = include_str!("../../../../docs/agents/kurama/start.md");

/// A chapter of the guide, `docs/agents/kurama/<name>.md`.
#[derive(Debug)]
pub struct Topic {
    name: &'static str,
    /// What else finds it: the commands it is about, and other words for it.
    also: &'static [&'static str],
    text: &'static str,
}

macro_rules! topic {
    ($name:literal $(, $also:literal)*) => {
        Topic {
            name: $name,
            also: &[$($also),*],
            text: include_str!(concat!("../../../../docs/agents/kurama/", $name, ".md")),
        }
    };
}

/// In the order `kurama agent all` prints them. A new chapter is a file, a
/// line here and a row in the list of `start.md`.
static TOPICS: [Topic; 14] = [
    topic!(
        "commands", "command", "exec", "env", "unset", "token", "login", "logout", "console",
        "agent"
    ),
    topic!("shell-completion", "completion", "init"),
    topic!("status"),
    topic!("api"),
    topic!("data"),
    topic!("db"),
    topic!("s3"),
    topic!("mcp"),
    topic!("diagnose"),
    topic!("obsidian"),
    topic!("setup", "config", "preset", "auth"),
    topic!("recipes", "recipe"),
    topic!("exit-codes", "exit-code", "errors"),
    topic!("rules", "policy", "audit"),
];

/// What `kurama agent [TOPIC]` prints.
#[derive(Debug, Clone, Copy)]
pub enum AgentPage {
    Start,
    Topic(&'static Topic),
    All,
}

impl AgentPage {
    pub fn parser() -> impl TypedValueParser<Value = Self> {
        let topics = TOPICS
            .iter()
            .map(|topic| PossibleValue::new(topic.name).aliases(topic.also));
        PossibleValuesParser::new(topics.chain([PossibleValue::new("all")])).map(|name| {
            TOPICS
                .iter()
                .find(|topic| topic.name == name || topic.also.contains(&name.as_str()))
                .map_or(Self::All, Self::Topic)
        })
    }

    pub fn text(self) -> String {
        match self {
            Self::Start => START.to_owned(),
            Self::Topic(topic) => topic.text.trim_end().to_owned() + "\n",
            Self::All => {
                let chapters = TOPICS.iter().map(|topic| topic.text.trim_end());
                let pages: Vec<_> = std::iter::once(START.trim_end()).chain(chapters).collect();
                pages.join("\n\n") + "\n"
            }
        }
    }

    /// The catalog of every command, what `kurama data`, `db` or `s3` takes,
    /// or the text of any other chapter.
    pub fn document(self) -> Value {
        let name = match self {
            Self::Start => return super::agent_catalog::catalog(),
            Self::Topic(topic) => topic.name,
            Self::All => "all",
        };
        match ClientKind::parse(name) {
            Some(ClientKind::Data) => super::data_contract::capabilities(),
            Some(ClientKind::Db) => super::db_contract::capabilities(),
            Some(ClientKind::S3) => super::s3_contract::capabilities(),
            None => json!({ "schema_version": 1, "topic": name, "text": self.text() }),
        }
    }
}

/// `docs/agents/SKILL.md`: what `kurama agent --skill` prints.
pub const AGENT_SKILL: &str = include_str!("../../../../docs/agents/SKILL.md");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::cli::args::build_command;

    /// The subcommands `text` names as `kurama <name>` in inline code, such
    /// as `` `kurama status --json` ``.
    fn commands_named(text: &str) -> Vec<String> {
        text.split("`kurama ")
            .skip(1)
            .map(|rest| {
                rest.chars()
                    .take_while(|c| !matches!(c, '`' | ' ' | '\n'))
                    .collect::<String>()
            })
            .filter(|word| !word.is_empty() && !word.starts_with(['-', '<']))
            .collect()
    }

    #[test]
    fn guide_names_only_commands_the_binary_has() {
        let command = build_command();
        // A hidden command is not for an agent either: it is for xtask. The
        // exception is `data` in a build without analytics: the guide is the
        // standard build's, and that build answers `kurama data` with a
        // DATA_INVALID line whose hint names the standard build.
        let known: Vec<&str> = command
            .get_subcommands()
            .filter(|c| !c.is_hide_set() || c.get_name() == "data")
            .map(|c| c.get_name())
            .collect();
        let named = commands_named(&AgentPage::All.text());
        // Both directions. A hand-written list of what the page must name
        // goes stale the way the page does -- `unset` was missing from the
        // page for as long as it was missing from the list -- so the list
        // comes from the binary, and only what an agent cannot use is left
        // out, by name and with the reason.
        let not_for_agents = [
            // clap's own; it prints the same help the binary already has.
            "help", // Shell setup for a person's rc file, covered in prose instead.
            "init",
            // Opens a browser, or with --no-browser prints a URL for a
            // person's browser, which an agent's run is refused. The Rules
            // section still says it needs `op`.
            "console",
        ];
        let mut missing: Vec<&str> = known
            .iter()
            .copied()
            .filter(|name| !not_for_agents.contains(name))
            .filter(|name| !named.iter().any(|named| named == name))
            .collect();
        missing.sort_unstable();
        assert!(
            missing.is_empty(),
            "the agent guide does not name these commands: {missing:?}; \
             add them, or add them to `not_for_agents` with the reason"
        );
        let mut unknown: Vec<String> = named
            .into_iter()
            .filter(|name| !known.contains(&name.as_str()))
            .collect();
        unknown.sort();
        unknown.dedup();
        assert!(
            unknown.is_empty(),
            "the agent guide names commands the binary lacks: {unknown:?}"
        );
    }

    /// The README and the pages of the guide, so their configuration samples
    /// are checked by the same parser that reads a real `config.toml`.
    fn guide() -> Vec<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        std::fs::read_dir(root.join("docs/guide"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
            .chain([root.join("README.md")])
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect()
    }

    /// `<...>` stands for a value a person fills in; TOML needs a real one.
    fn without_placeholders(sample: &str) -> String {
        let mut out = String::with_capacity(sample.len());
        let mut rest = sample;
        while let Some(start) = rest.find('<') {
            match rest[start..].find('>') {
                Some(end) => {
                    out.push_str(&rest[..start]);
                    out.push('x');
                    rest = &rest[start + end + 1..];
                }
                None => break,
            }
        }
        out.push_str(rest);
        out
    }

    /// Fenced blocks of one language, fence markers and indentation removed.
    fn fenced_blocks<'a>(text: &'a str, language: &str) -> Vec<String> {
        let mut blocks = Vec::new();
        let mut current: Option<(usize, Vec<&'a str>)> = None;
        for line in text.lines() {
            let trimmed = line.trim_start();
            match &mut current {
                Some((indent, lines)) => {
                    if trimmed.starts_with("```") {
                        blocks.push(
                            lines
                                .iter()
                                .map(|line| line.get(*indent..).unwrap_or(line.trim_start()))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                        current = None;
                    } else {
                        lines.push(line);
                    }
                }
                None if trimmed == format!("```{language}") => {
                    current = Some((line.len() - trimmed.len(), Vec::new()));
                }
                None => {}
            }
        }
        blocks
    }

    /// An agent copies these samples, so a key the parser no longer accepts
    /// or a sample that is not the shape it claims has to fail here.
    #[test]
    fn the_configuration_samples_parse_as_configuration() {
        let samples: Vec<String> = guide()
            .iter()
            .chain([&AgentPage::All.text()])
            .flat_map(|text| fenced_blocks(text, "toml"))
            .collect();
        assert!(
            samples.len() >= 2,
            "no toml samples found: {}",
            samples.len()
        );
        for sample in samples {
            // `<name>` reads as a placeholder to a person and as a syntax
            // error to TOML, so give every one of them a real name.
            let sample = without_placeholders(&sample);
            crate::adapters::config::Config::parse(&sample).unwrap_or_else(|error| {
                panic!("a documented config.toml is invalid: {error}\n{sample}")
            });
        }
    }

    #[test]
    fn the_json_samples_are_json() {
        let samples = fenced_blocks(&AgentPage::All.text(), "json");
        assert!(!samples.is_empty(), "no json samples found");
        for sample in samples {
            serde_json::from_str::<serde_json::Value>(&sample).unwrap_or_else(|error| {
                panic!("a documented JSON sample is not JSON: {error}\n{sample}")
            });
        }
    }

    /// The minimal OpenAPI description the setup chapter tells an agent to
    /// write for an API that publishes none: copied as it is, it has to
    /// list its operations with no warning, one with a path parameter it
    /// does not declare.
    #[test]
    fn the_minimal_openapi_sample_lists_its_operations() {
        let samples = fenced_blocks(&AgentPage::All.text(), "yaml");
        assert_eq!(samples.len(), 1, "one minimal OpenAPI sample");
        assert_eq!(
            format!("{}\n", samples[0]),
            include_str!("../../../../tests/fixtures/openapi/minimal.yaml"),
            "the scenarios run the documented sample"
        );
        let spec = crate::adapters::openapi::parse_spec(
            &crate::domain::types::api_spec::SpecFormat::OpenApi,
            samples[0].as_bytes(),
        )
        .unwrap_or_else(|error| panic!("the sample does not load: {error}\n{}", samples[0]));
        assert!(spec.warnings.is_empty(), "{:?}", spec.warnings);
        let operations: Vec<(&str, &str)> = spec
            .operations
            .iter()
            .map(|op| (op.id.as_str(), op.path.as_str()))
            .collect();
        assert_eq!(
            operations,
            [
                ("users/myself", "/api/v2/users/myself"),
                ("issues/list", "/api/v2/issues"),
                ("issues/get", "/api/v2/issues/{issueIdOrKey}"),
            ]
        );
        let undeclared = &spec.operations[2].parameters[0];
        assert_eq!(undeclared.name, "issueIdOrKey");
        assert!(undeclared.required);
    }

    /// It is read whole, or not at all: a caller cuts a long page.
    #[test]
    fn the_first_page_is_short_and_lists_every_topic() {
        assert!(START.starts_with("# kurama for agents and scripts\n"));
        assert!(START.lines().count() < 150);
        let listed: Vec<&str> = START
            .lines()
            .filter_map(|line| line.strip_prefix("| `")?.split('`').next())
            .collect();
        let mut names: Vec<&str> = TOPICS.iter().map(|topic| topic.name).collect();
        for name in &listed {
            let at = names.iter().position(|other| other == name);
            names.remove(at.unwrap_or_else(|| panic!("{name} is no topic, or is listed twice")));
        }
        assert!(names.is_empty(), "start.md does not list {names:?}");
    }

    /// `kurama agent exec` is a guess as good as `kurama agent commands`.
    #[test]
    fn the_name_of_a_command_finds_its_chapter() {
        for command in build_command().get_subcommands() {
            let name = command.get_name();
            if command.is_hide_set() {
                continue;
            }
            let found = build_command().try_get_matches_from(["kurama", "agent", name]);
            assert!(found.is_ok(), "`kurama agent {name}` finds no chapter");
        }
    }

    #[test]
    fn all_is_every_page_once() {
        let all = AgentPage::All.text();
        for text in TOPICS.iter().map(|topic| topic.text).chain([START]) {
            assert_eq!(all.matches(text.trim_end()).count(), 1);
        }
        assert!(!all.contains("\n\n\n"));
    }

    #[test]
    fn skill_has_frontmatter_and_points_at_the_guide() {
        assert!(AGENT_SKILL.starts_with("---\nname: kurama\ndescription: "));
        let body = &AGENT_SKILL["---\n".len()..];
        let (frontmatter, rest) = body.split_once("\n---\n").expect("frontmatter closes");
        let keys: Vec<(&str, &str)> = frontmatter
            .lines()
            .filter_map(|line| line.split_once(": "))
            .collect();
        assert!(
            keys.contains(&("name", "kurama")),
            "the frontmatter must keep `name: kurama`"
        );
        assert!(
            keys.iter()
                .any(|(key, value)| *key == "description" && !value.is_empty()),
            "the frontmatter must keep a `description` saying when to use kurama"
        );
        assert!(rest.contains("`kurama agent`"));
        assert!(rest.contains("op://"));
    }

    #[test]
    fn commands_named_reads_inline_code() {
        let text = "Run `kurama status --json`, then `kurama exec <p> -- ls`.\n\
                    `kurama` alone is the TUI; `kurama --version` prints it.\n\
                    kurama turns a source into credentials (prose, not a command).\n";
        assert_eq!(commands_named(text), ["status", "exec"]);
    }
}
