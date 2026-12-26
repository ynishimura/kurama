//! Whether this run is an agent's, and the `[agent]` refusal of a call made without `--confirm`.
//!
//! A person is never held to the policy: only a process whose environment
//! `find_agent_mark` recognises is. The decision is made before any credential
//! is read, so a refused call reaches no STS, no 1Password and no API.

use serde::Serialize;

use crate::adapters::config::Config;
use crate::domain::functions::agent_policy::{AgentPolicy, describe_refusal, find_agent_mark};
use crate::domain::functions::audit::path_of;
use crate::domain::functions::operation_command::shell_quote;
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
#[error("the [agent] policy refuses {what}: {why}")]
pub struct AgentPolicyDenied {
    pub what: String,
    pub why: String,
}

/// `console --no-browser` in an agent's run. The URL it prints signs its
/// holder in to the console with the role, so no `--confirm` and no key of
/// the policy hands it to an agent: a person runs it themselves.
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
    /// Refused until a person agreed.
    NeedsConfirm(String),
    /// Refused, whoever agreed.
    Refused(String),
}

/// The rules this run's requests to the `[api.<api>]` are held to; `None`
/// for a person, or when `--confirm` says a person agreed.
pub fn api_policy(
    config: &Config,
    api: &str,
    agent_run: bool,
    confirmed: bool,
) -> Option<AgentPolicy> {
    (agent_run && !confirmed).then(|| {
        config
            .agent
            .policy_for(config.api.get(api).and_then(|api| api.agent.as_ref()))
    })
}

/// The headers in which a request names the method a server takes it for. A
/// server behind CGI reads `_` in a name as `-`.
const METHOD_HEADERS: [&str; 3] = [
    "x-http-method-override",
    "x-http-method",
    "x-method-override",
];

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
        checked.map_err(|refusal| AgentPolicyDenied {
            what: "this call".to_owned(),
            why: format!("{}{said}", describe_refusal(&refusal, method)),
        })
    };
    check(&request.method, "")?;
    for (name, method) in &request.headers {
        let name = name.to_ascii_lowercase().replace('_', "-");
        if METHOD_HEADERS.contains(&name.as_str()) {
            check(method, &format!(" (the method its {name} header names)"))?;
        }
    }
    Ok(())
}

/// Whether `db --commit` may run: an agent's run needs `--confirm`, whatever
/// `allow_write` says.
pub fn check_db_commit(agent_run: bool, confirmed: bool) -> Result<(), AgentPolicyDenied> {
    if agent_run && !confirmed {
        return Err(AgentPolicyDenied {
            what: "db --commit".to_owned(),
            why: "an agent's change is rolled back unless a person confirmed it".to_owned(),
        });
    }
    Ok(())
}

/// Whether an AWS role that `exec` or `env` hands to an agent gets
/// ReadOnlyAccess.
pub fn role_is_read_only(config: &Config, agent_run: bool, confirmed: bool) -> bool {
    agent_run && !confirmed && config.agent.exec_readonly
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
        confirmed: bool,
    ) -> Result<(), AgentPolicyDenied> {
        check_api_request(
            api_policy(config, api, agent_run, confirmed).as_ref(),
            request,
        )
    }

    #[test]
    fn a_person_or_a_confirmed_call_is_never_refused() {
        let config = Config::parse(CONFIG).unwrap();
        let request = post("https://pets.example/v1/pets");
        assert!(check(&config, "pets", &request, false, false).is_ok());
        assert!(check(&config, "pets", &request, true, true).is_ok());
        let error = check(&config, "pets", &request, true, false).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the [agent] policy refuses this call: POST is not in allow_methods"
        );
    }

    #[test]
    fn the_api_section_widens_the_methods_and_the_query_is_not_the_path() {
        let config = Config::parse(CONFIG).unwrap();
        assert!(
            check(
                &config,
                "open",
                &post("https://open.example/x"),
                true,
                false
            )
            .is_ok()
        );
        let config = Config::parse(&format!(
            "{CONFIG}\n[agent]\ndeny_paths = [\"/v1/admin*\"]\n"
        ))
        .unwrap();
        let get = HttpRequest::new("GET", "https://pets.example/v1/pets?q=/v1/admin");
        assert!(check(&config, "pets", &get, true, false).is_ok());
        let admin = HttpRequest::new("GET", "https://pets.example/v1/admin/users");
        assert!(check(&config, "pets", &admin, true, false).is_err());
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
            let checked = check(&config, "open", &request, true, false);
            assert_eq!(checked.is_ok(), allowed, "{name}: {method}");
            assert!(check(&config, "open", &request, true, true).is_ok());
        }
    }

    #[test]
    fn db_commit_and_exec_follow_the_agent_run_and_the_confirmation() {
        assert!(check_db_commit(false, false).is_ok());
        assert!(check_db_commit(true, true).is_ok());
        assert!(check_db_commit(true, false).is_err());
        let config = Config::parse("").unwrap();
        assert!(role_is_read_only(&config, true, false));
        assert!(!role_is_read_only(&config, false, false));
        assert!(!role_is_read_only(&config, true, true));
        let config = Config::parse("[agent]\nexec_readonly = false\n").unwrap();
        assert!(!role_is_read_only(&config, true, false));
    }

    #[test]
    #[serial_test::serial]
    fn the_environment_says_whose_run_it_is() {
        let previous = std::env::var_os(AGENT_ENV);
        for (value, expected) in [("0", None), ("1", Some(AGENT_ENV))] {
            test_env::set_or_remove(AGENT_ENV, Some(value));
            assert_eq!(agent_mark(), expected, "{value:?}");
        }
        test_env::set_or_remove(AGENT_ENV, previous.as_ref());
    }
}
