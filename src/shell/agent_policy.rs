//! Whether this run is an agent's, and what the `[agent]` policy refuses it.
//!
//! A person is never held to the policy: only a process whose environment
//! `find_agent_mark` recognises is. The decision is made before any credential
//! is read, so a refused call reaches no STS, no 1Password and no API. The
//! person at this Mac can let one through (`approval`).

use serde::Serialize;

use crate::adapters::config::Config;
use crate::domain::functions::agent_policy::{
    AgentPolicy, describe_refusal, find_agent_mark, method_headers,
};
use crate::domain::functions::audit::path_of;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::terminal_text::one_line;
use crate::domain::types::approval::Answer;
use crate::domain::types::http::HttpRequest;
use crate::domain::types::{AuthSource, SecretRef};
use crate::shell::tui::terminal::stderr_is_a_terminal;

pub use crate::domain::functions::agent_policy::AGENT_ENV;

/// The variable that marks this process as an agent's.
pub fn agent_mark() -> Option<&'static str> {
    find_agent_mark(|name| std::env::var_os(name))
}

/// What to add to a hint at a terminal that is taken for an agent's: a person
/// may type there, as an agent's command can open one that has its variables.
/// The JSON documents, which are for the agent, do not have it.
pub fn explain_inherited_mark() -> String {
    match agent_mark().filter(|_| stderr_is_a_terminal()) {
        Some(mark) => format!(
            "; {mark} is set, which makes this an agent's run: a person who types here unsets it"
        ),
        None => String::new(),
    }
}

/// Whether this process runs for an agent.
pub fn is_agent_run() -> bool {
    agent_mark().is_some()
}

/// A call the `[agent]` policy does not let an agent make on its own.
#[derive(Debug, thiserror::Error)]
#[error("the [agent] policy refuses {what}: {why}{}", answer_text(.answer))]
pub struct AgentPolicyDenied {
    pub what: String,
    pub why: String,
    /// `None` where nobody is asked.
    pub answer: Option<Answer>,
    /// What a person does to allow it for every agent run, where a key does.
    pub allowed_by: Option<&'static str>,
}

fn answer_text(answer: &Option<Answer>) -> String {
    answer.map_or_else(String::new, |answer| format!("; {}", answer.reason()))
}

/// Shows a question to the person at this Mac.
pub type AskPerson = fn(&str) -> Answer;

impl AgentPolicyDenied {
    pub fn new(what: impl Into<String>, why: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            why: why.into(),
            answer: None,
            allowed_by: None,
        }
    }

    pub fn allowed_by(self, change: &'static str) -> Self {
        Self {
            allowed_by: Some(change),
            ..self
        }
    }

    /// The refusal stands unless the person who is asked `question` agrees.
    pub fn unless_approved(self, ask: AskPerson, question: &str) -> Result<(), Self> {
        match ask(question) {
            Answer::Yes => Ok(()),
            answer => Err(Self {
                answer: Some(answer),
                ..self
            }),
        }
    }

    /// What an agent does about it.
    pub fn hint(&self) -> String {
        let allow = self.allowed_by.map_or_else(String::new, |change| {
            format!("; to allow it for every agent run, they {change}")
        });
        match self.answer {
            Some(Answer::No) => {
                "do not run it again and do not reach the same in another way; say what it was for, and go on without it".into()
            }
            Some(Answer::Timeout) => format!(
                "say what the call is for, and run it once more when the person is at this Mac{allow}"
            ),
            Some(Answer::Mcp) | None => format!(
                "a person runs it themselves in a terminal of this machine{allow}"
            ),
            Some(_) => format!(
                "a person runs it themselves in a terminal of this machine{}{allow}",
                typed_command(std::env::args().skip(1)).map_or_else(String::new, |command| format!(": `{command}`"))
            ),
        }
    }
}

/// `allowed_by` of a request.
const WIDEN_RULES: &str = "widen [agent] or [api.<name>.agent] in config.toml";

/// How much of a hint a command may take.
const COMMAND_CHARS: usize = 300;

/// kurama with `args` as a person can type it, unless a hint would cut or
/// change it.
fn typed_command(args: impl Iterator<Item = String>) -> Option<String> {
    let words: Vec<String> = args.map(|word| shell_quote(&word)).collect();
    let command = format!("kurama {}", words.join(" "));
    (command.chars().count() <= COMMAND_CHARS && one_line(&command) == command).then_some(command)
}

/// `console --no-browser` in an agent's run. The URL it prints signs its
/// holder in to the console with the role, so no answer and no key of the
/// policy hands it to an agent: a person runs it themselves.
#[derive(Debug, thiserror::Error)]
#[error(
    "the [agent] policy refuses console --no-browser on '{0}': the sign-in URL is a person's to open"
)]
pub struct ConsoleUrlDenied(pub String);

/// What an agent's run may not do with the key a person pasted. An agent uses
/// it, through `api` or in the environment of the command it runs.
#[derive(Debug, thiserror::Error)]
pub enum PastedKeyDenied {
    /// `token` and `env`.
    #[error(
        "the [agent] policy refuses {verb} on '{name}': it would print the key a person pasted"
    )]
    Print { verb: &'static str, name: String },
    #[error(
        "the [agent] policy refuses logout on '{0}': it would remove the key a person pasted, which kurama cannot fetch again"
    )]
    Remove(String),
}

impl PastedKeyDenied {
    pub fn hint(&self) -> String {
        match self {
            Self::Print { name, .. } => format!(
                "call it with `kurama api`, which does not show the key; `kurama exec {} -- <command>` gives the key to that command",
                shell_quote(name)
            ),
            Self::Remove(name) => format!(
                "ask a person to run `kurama logout {}` themselves in a terminal",
                shell_quote(name)
            ),
        }
    }
}

/// Whether `verb` may print the credential of `source`.
pub fn check_printing(
    source: &AuthSource,
    verb: &'static str,
    agent_run: bool,
) -> Result<(), PastedKeyDenied> {
    match source {
        AuthSource::Token(token) if agent_run && matches!(token.token, SecretRef::Keychain(_)) => {
            Err(PastedKeyDenied::Print {
                verb,
                name: token.name.clone(),
            })
        }
        AuthSource::Token(_) | AuthSource::OAuth(_) | AuthSource::Secrets(_) => Ok(()),
    }
}

/// What an agent's run of a call would be told, for a plan that sends nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "decision", content = "reason")]
pub enum AgentDecision {
    Allowed,
    /// The person at this Mac is asked.
    NeedsApproval(String),
    /// Refused, and nobody is asked.
    Refused(String),
}

/// The rules this run's requests to the `[api.<api>]` are held to; `None`
/// for a person.
pub fn api_policy(config: &Config, api: &str, agent_run: bool) -> Option<AgentPolicy> {
    agent_run.then(|| {
        config
            .agent
            .policy_for(config.api.get(api).and_then(|api| api.agent.as_ref()))
    })
}

/// Whether `request` may be sent under `policy`: its method, and one that a
/// header names in its place; the path is the URL's, without its query.
pub fn check_api_request(
    policy: Option<&AgentPolicy>,
    request: &HttpRequest,
) -> Result<(), AgentPolicyDenied> {
    let Some(policy) = policy else {
        return Ok(());
    };
    let path = path_of(&request.url);
    let check = |method: &str, said: &str| {
        let checked = policy.check(method, &path);
        checked.map_err(|refusal| {
            let why = format!("{}{said}", describe_refusal(&refusal, method));
            AgentPolicyDenied::new("this call", why).allowed_by(WIDEN_RULES)
        })
    };
    check(&request.method, "")?;
    for (name, method) in method_headers(request) {
        check(method, &format!(" (the method its {name} header names)"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;

    const CONFIG: &str = "[api.pets]\nbase_url = \"https://pets.example/v1\"\n\n\
                          [api.open]\nbase_url = \"https://open.example\"\n\n\
                          [api.open.agent]\nallow_methods = [\"GET\", \"POST\"]\n";

    fn post(url: &str) -> HttpRequest {
        HttpRequest::new("POST", url)
    }

    fn check(
        config: &Config,
        api: &str,
        request: &HttpRequest,
        agent_run: bool,
    ) -> Result<(), AgentPolicyDenied> {
        check_api_request(api_policy(config, api, agent_run).as_ref(), request)
    }

    #[test]
    fn a_persons_call_is_never_refused() {
        let config = Config::parse(CONFIG).unwrap();
        let request = post("https://pets.example/v1/pets");
        assert!(check(&config, "pets", &request, false).is_ok());
        let error = check(&config, "pets", &request, true).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the [agent] policy refuses this call: POST is not in allow_methods"
        );
    }

    #[test]
    fn a_hint_has_the_command_only_where_it_can_be_typed_as_it_is() {
        let typed = |args: &[&str]| typed_command(args.iter().map(|&arg| arg.to_owned()));
        assert_eq!(
            typed(&["api", "pets", "/pets", "-d", "{\"a\": \"b\"}"]).as_deref(),
            Some("kurama api pets /pets -d '{\"a\": \"b\"}'")
        );
        assert_eq!(typed(&["api", "pets", "-d", "two\nlines"]), None);
        assert_eq!(typed(&["api", "pets", "-d", &"x".repeat(300)]), None);
    }

    #[test]
    fn a_refusal_says_what_came_of_asking() {
        let denied = || AgentPolicyDenied::new("db --commit", "it keeps a change");
        assert!(denied().unless_approved(|_| Answer::Yes, "?").is_ok());
        let refused = denied()
            .unless_approved(|_| Answer::Locked, "?")
            .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the [agent] policy refuses db --commit: it keeps a change; nobody could be asked, because the screen is locked"
        );
        assert!(
            refused
                .hint()
                .contains("in a terminal of this machine: `kurama ")
        );
        let refused = denied().unless_approved(|_| Answer::No, "?").unwrap_err();
        assert!(refused.hint().starts_with("do not run it again"));
    }

    #[test]
    fn the_api_section_widens_the_methods_and_the_query_is_not_the_path() {
        let config = Config::parse(CONFIG).unwrap();
        let open = post("https://open.example/x");
        assert!(check(&config, "open", &open, true).is_ok());
        let config = Config::parse(&format!(
            "{CONFIG}\n[agent]\ndeny_paths = [\"/v1/admin*\"]\n"
        ))
        .unwrap();
        let get = HttpRequest::new("GET", "https://pets.example/v1/pets?q=/v1/admin");
        assert!(check(&config, "pets", &get, true).is_ok());
        let admin = HttpRequest::new("GET", "https://pets.example/v1/admin/users");
        assert!(check(&config, "pets", &admin, true).is_err());
    }

    /// A server that reads such a header deletes on this POST.
    #[test]
    fn a_method_named_in_a_header_is_held_to_the_rules_too() {
        let config = Config::parse(CONFIG).unwrap();
        for (name, method, allowed) in [
            ("X-HTTP-Method-Override", "GET", true),
            ("X-HTTP-Method-Override", "DELETE", false),
            ("x-http-method", "delete", false),
            ("X-Method-Override", "MERGE", false),
            ("X_HTTP_Method-Override", "DELETE", false),
            ("X-Trace", "DELETE", true),
        ] {
            let request = post("https://open.example/x").with_header(name, method);
            let checked = check(&config, "open", &request, true);
            assert_eq!(checked.is_ok(), allowed, "{name}: {method}");
        }
    }

    #[test]
    #[serial_test::serial]
    fn the_environment_says_whose_run_it_is() {
        let previous = std::env::var_os(AGENT_ENV);
        for value in ["0", "1"] {
            test_env::set_or_remove(AGENT_ENV, Some(value));
            assert_eq!(agent_mark(), Some(AGENT_ENV), "{value:?}");
        }
        test_env::set_or_remove(AGENT_ENV, previous.as_ref());
    }
}
