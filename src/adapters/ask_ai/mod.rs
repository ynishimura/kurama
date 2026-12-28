//! The AIs that a screen can ask: the models of Ollama, `claude`, `codex` or a command of the person, which of them are here, and what one answers.
//!
//! What they are given is the prompt alone. No credential is read for them:
//! Claude Code and Codex use the sign-in that they have.

mod ollama;
mod program;

use std::time::Duration;

use crate::adapters::config::tui::{AskConfig, AskName};
use crate::adapters::program_path::find_program;
use crate::domain::types::asked_ai::AskedAi;
use crate::domain::types::limits::ASK;

/// The AIs that can be asked, the first one to ask first: the local models, then
/// Claude Code and Codex, unless `[tui] ask` names another one.
pub async fn find_ais(ask: Option<&AskConfig>) -> Vec<AskedAi> {
    let first = match ask {
        Some(AskConfig::Command(words)) => return vec![AskedAi::Command(words.clone())],
        Some(AskConfig::Named(AskName::Copy)) => return Vec::new(),
        Some(AskConfig::Named(name)) => Some(*name),
        None => None,
    };
    let models = ollama::find_models().await;
    let claude = find_program("claude").ok().map(AskedAi::ClaudeCode);
    let codex = find_program("codex").ok().map(AskedAi::Codex);
    let models = models.into_iter().map(AskedAi::Ollama);
    let mut found: Vec<_> = models.chain(claude).chain(codex).collect();
    let is_first = |ai: &AskedAi| {
        matches!(
            (first, ai),
            (Some(AskName::Ollama), AskedAi::Ollama(_))
                | (Some(AskName::Claude), AskedAi::ClaudeCode(_))
                | (Some(AskName::Codex), AskedAi::Codex(_))
        )
    };
    found.sort_by_key(|ai| !is_first(ai));
    found
}

/// What the AI says, or why it does not. Whoever drops this asks it no more, and
/// a program that was started for it is ended.
pub async fn ask_ai(ai: &AskedAi, prompt: &str) -> Result<String, String> {
    let limit = answer_limit();
    let answer = async {
        match ai {
            AskedAi::Ollama(model) => ollama::ask_model(model, prompt).await,
            AskedAi::ClaudeCode(path) => program::ask(path, &claude_arguments(), prompt).await,
            AskedAi::Codex(path) => program::ask(path, &codex_arguments(), prompt).await,
            AskedAi::Command(words) => {
                let (name, arguments) = words.split_first().expect("a command has a word");
                let path = find_program(name).map_err(|error| format!("{name}: {error}"))?;
                let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
                program::ask(&path, &arguments, prompt).await
            }
        }
    };
    let answer = tokio::time::timeout(limit, answer).await;
    let answer = answer.map_err(|_| format!("no answer in {} seconds", limit.as_secs()))??;
    match answer.trim().is_empty() {
        true => Err("the answer is empty".into()),
        false => Ok(answer),
    }
}

fn answer_limit() -> Duration {
    #[cfg(feature = "test-fakes")]
    let seconds = std::env::var("KURAMA_TEST_ASK_SECONDS").ok();
    #[cfg(not(feature = "test-fakes"))]
    let seconds: Option<String> = None;
    let seconds = seconds.map(|seconds| seconds.parse().expect("a number of seconds"));
    Duration::from_secs(seconds.unwrap_or(ASK.answer_secs))
}

/// Claude Code without a tool, a setting, a plugin or a server of MCP, and with
/// nothing that is kept.
fn claude_arguments() -> [&'static str; 13] {
    [
        "-p",
        "--model",
        "sonnet",
        "--tools",
        "",
        "--restricted",
        "--safe-mode",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--no-chrome",
        "--system-prompt",
        "You write SQL and jq. Answer at once, with the code block that is asked for.",
    ]
}

/// Codex without its configuration, but with its sign-in, which it looks for in
/// the keychain too where it is told so. The features that are off are its tools
/// that run a command, read a file or reach a service.
fn codex_arguments() -> [&'static str; 30] {
    [
        "exec",
        "--ephemeral",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--color",
        "never",
        "--ignore-user-config",
        "--ignore-rules",
        "--no-subagents",
        "--disable",
        "shell_tool",
        "--disable",
        "view_image",
        "--disable",
        "image_generation",
        "--disable",
        "apps",
        "--disable",
        "plugins",
        "--disable",
        "hooks",
        "--disable",
        "memories",
        "-c",
        "web_search=\"disabled\"",
        "-c",
        "cli_auth_credentials_store=\"auto\"",
        "-c",
        "model_reasoning_effort=\"low\"",
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scenarios set a shorter one, and it is there that an AI is ended by it.
    #[test]
    fn ask_ai_an_answer_has_the_seconds_of_the_guide() {
        assert_eq!(answer_limit(), Duration::from_secs(ASK.answer_secs));
    }

    #[tokio::test]
    async fn ask_ai_a_command_is_alone_and_copy_is_none() {
        let words = vec!["llm".to_owned(), "-m".to_owned()];
        let command = AskConfig::Command(words.clone());
        assert_eq!(find_ais(Some(&command)).await, [AskedAi::Command(words)]);
        let copy = AskConfig::Named(AskName::Copy);
        assert_eq!(find_ais(Some(&copy)).await, []);
    }

    #[tokio::test]
    async fn ask_ai_a_command_gets_its_arguments_and_an_empty_answer_is_none() {
        let command =
            |words: &[&str]| AskedAi::Command(words.iter().map(|w| (*w).into()).collect());
        let answer = ask_ai(&command(&["sed", "s/one/two/"]), "one").await;
        assert_eq!(answer.as_deref(), Ok("two"));
        let answer = ask_ai(&command(&["true"]), "one").await;
        assert_eq!(answer, Err("the answer is empty".into()));
        let missing = ask_ai(&command(&["no-such-command"]), "one").await;
        assert!(missing.unwrap_err().starts_with("no-such-command: "));
    }
}
