//! Asks the person at this Mac about a call of an agent that the `[agent]` policy refuses or a change of that policy, and holds what they agreed to for the rest of the run.
//!
//! The question comes before any credential is read, and a yes is for one run:
//! nothing is stored.

use std::sync::Mutex;

use anyhow::Result;

use crate::adapters::config::writer::{ConfigFile, Validated};
#[cfg(not(feature = "test-fakes"))]
use crate::adapters::device_owner as person;
#[cfg(feature = "test-fakes")]
use crate::adapters::person_stand_in as person;
use crate::console::progress;
use crate::domain::functions::agent_policy::{AgentPolicy, method_headers};
use crate::domain::functions::api_request::diagnostic_origin;
use crate::domain::functions::approval_question::{CallWords, ask_to_change_rules, ask_to_send};
use crate::domain::functions::audit::path_of;
use crate::domain::types::HttpRequest;
use crate::domain::types::approval::{ANSWER_SECONDS, Answer};
use crate::shell::agent_policy::{AgentPolicyDenied, AskPerson, check_api_request, is_agent_run};
use crate::shell::audit::{self, Call, MCP_CALL_ENV, note_approval};

/// Whether `kurama mcp` made this call: a remote client opens no dialog here.
pub fn is_mcp_call() -> bool {
    std::env::var_os(MCP_CALL_ENV).is_some()
}

/// The question to show, or why nobody is asked, which a dry run says too.
pub fn check_question(question: Option<&str>) -> Result<&str, Answer> {
    if is_mcp_call() {
        return Err(Answer::Mcp);
    }
    question.ok_or(Answer::TooLong)
}

/// Asks where there is a question to show. The audit log keeps the answer and not
/// the question.
pub fn ask_person(question: Option<&str>) -> Answer {
    let answer = match check_question(question) {
        Err(unasked) => unasked,
        Ok(question) => {
            progress!(
                "# Asking the person at this Mac with Touch ID, for at most {ANSWER_SECONDS} seconds"
            );
            person::ask(question)
        }
    };
    note_approval(answer);
    answer
}

/// A save of config.toml that changes the rules for agents.
struct RuleChange {
    /// `[agent], [api.pets]`.
    names: String,
    /// `None` where macOS has no room for all of it.
    question: Option<String>,
}

impl RuleChange {
    fn find(file: &ConfigFile, validated: &Validated) -> Result<Option<Self>> {
        let sections = file.changed_rules(validated)?;
        if sections.is_empty() {
            return Ok(None);
        }
        let lines = file.changed_lines(validated, &sections)?;
        let headers: Vec<String> = sections.iter().map(|name| format!("[{name}]")).collect();
        Ok(Some(Self {
            names: headers.join(", "),
            question: ask_to_change_rules(&file.path().display().to_string(), &lines),
        }))
    }

    fn describe(&self) -> String {
        format!("it changes the rules for agents ({})", self.names)
    }
}

/// Save the checked config.toml. An agent's run that changes the rules for agents
/// asks the person first, and is in the audit log.
pub fn save_config(file: &ConfigFile, validated: Validated) -> Result<()> {
    if is_agent_run()
        && let Some(change) = RuleChange::find(file, &validated)?
    {
        let call = Call {
            command: "config",
            target: &change.names,
            program: None,
        };
        audit::begin(call, &file.config().unwrap_or_default(), true);
        AgentPolicyDenied::new("this change of config.toml", change.describe())
            .shortened_by("change fewer keys in one command")
            .unless_approved(ask_person, change.question.as_deref())?;
    }
    Ok(file.lock()?.write(validated)?)
}

/// What a `--dry-run` says about the question [`save_config`] asks.
pub fn foresee_question(file: &ConfigFile, validated: &Validated) -> Result<Option<String>> {
    let change = RuleChange::find(file, validated)?;
    Ok(change.map(|change| {
        let why = change.describe();
        match check_question(change.question.as_deref()) {
            Ok(_) => format!(
                "in an agent's run the person at this Mac is asked before this is saved: {why}"
            ),
            Err(unasked) => format!("refused in an agent's run: {why}; {}", unasked.reason()),
        }
    }))
}

/// What the requests of one `kurama api` are held to.
pub struct ApiGate {
    /// `None` in a person's run.
    policy: Option<AgentPolicy>,
    words: CallWords,
    ask: AskPerson,
    agreed: Mutex<Option<Agreed>>,
}

/// What a yes is for. The query of a request may still change, as the next page
/// has another one and a description says which `-P` go there.
#[derive(PartialEq)]
struct Agreed {
    method: String,
    renamed: Vec<String>,
    place: String,
}

impl Agreed {
    fn on(request: &HttpRequest) -> Self {
        Self {
            method: request.method.clone(),
            renamed: method_headers(request)
                .map(|(_, method)| method.to_owned())
                .collect(),
            place: diagnostic_origin(&request.url) + &path_of(&request.url),
        }
    }
}

impl ApiGate {
    pub fn new(policy: Option<AgentPolicy>, words: CallWords, ask: AskPerson) -> Self {
        Self {
            policy,
            words,
            ask,
            agreed: Mutex::new(None),
        }
    }

    pub fn policy(&self) -> Option<&AgentPolicy> {
        self.policy.as_ref()
    }

    /// What the person is asked about `request`.
    pub fn question(&self, request: &HttpRequest) -> Option<String> {
        ask_to_send(request, &self.words)
    }

    /// Whether `request` may be sent: the policy lets it through, or the person
    /// agrees to it now or did when it was last checked.
    pub fn check(&self, request: &HttpRequest) -> Result<(), AgentPolicyDenied> {
        let Err(denied) = check_api_request(self.policy(), request) else {
            return Ok(());
        };
        let asked = Agreed::on(request);
        let mut agreed = self.agreed.lock().unwrap_or_else(|e| e.into_inner());
        if agreed.as_ref() != Some(&asked) {
            denied.unless_approved(self.ask, self.question(request).as_deref())?;
            *agreed = Some(asked);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// A yes holds for the method, the ones headers name, and the path it was
    /// given for, and for the last of them only.
    #[test]
    fn a_request_that_is_not_the_one_agreed_to_is_asked_again() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        fn yes(_: Option<&str>) -> Answer {
            ASKED.fetch_add(1, Ordering::SeqCst);
            Answer::Yes
        }
        let policy = AgentPolicy {
            allow_methods: vec!["GET".into()],
            allow_paths: Vec::new(),
            deny_paths: Vec::new(),
        };
        let gate = ApiGate::new(Some(policy), CallWords::default(), yes);
        let request = |method: &str, url: &str| HttpRequest::new(method, url);
        let on = "https://pets.example/pets/1";
        for (request, asked) in [
            (request("GET", on), 0),
            (request("PUT", on), 1),
            (request("PUT", &format!("{on}?page=2")), 1),
            (request("DELETE", on), 2),
            (request("DELETE", "https://pets.example/pets/2"), 3),
            (request("DELETE", "https://cats.example/pets/2"), 4),
            (request("DELETE", on), 5),
            (
                request("DELETE", on).with_header("X-HTTP-Method", "PURGE"),
                6,
            ),
        ] {
            gate.check(&request).unwrap();
            assert_eq!(ASKED.load(Ordering::SeqCst), asked, "{request:?}");
        }
    }

    #[test]
    fn only_a_yes_lets_it_through() {
        let policy = AgentPolicy {
            allow_methods: vec!["GET".into()],
            allow_paths: Vec::new(),
            deny_paths: Vec::new(),
        };
        let asks: [(AskPerson, Answer); 3] = [
            (|_| Answer::No, Answer::No),
            (|_| Answer::Timeout, Answer::Timeout),
            (|_| Answer::NotShown, Answer::NotShown),
        ];
        for (ask, answer) in asks {
            let gate = ApiGate::new(Some(policy.clone()), CallWords::default(), ask);
            let request = HttpRequest::new("POST", "https://pets.example/pets");
            let denied = gate.check(&request).unwrap_err();
            assert_eq!(denied.answer, Some(answer));
        }
    }
}
