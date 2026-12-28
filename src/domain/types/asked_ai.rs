//! An AI on this computer that a question can be given to, and what the person is told of it before.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskedAi {
    Ollama(OllamaModel),
    /// Where `claude` is.
    ClaudeCode(PathBuf),
    /// Where `codex` is.
    Codex(PathBuf),
    /// The words of `[tui] ask`.
    Command(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaModel {
    pub name: String,
    /// `http://127.0.0.1:11434`.
    pub address: String,
    pub place: ModelPlace,
    /// The tokens that the prompt and the answer can have together.
    pub context: usize,
}

/// Where a model runs that Ollama has in its list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelPlace {
    ThisComputer,
    /// The Ollama of another one.
    Address(String),
    /// Ollama hands the prompt on to this host.
    Cloud(String),
}

impl AskedAi {
    pub fn name(&self) -> String {
        match self {
            Self::Ollama(model) => format!("{} in Ollama", model.name),
            Self::ClaudeCode(_) => "Claude Code".into(),
            Self::Codex(_) => "Codex".into(),
            Self::Command(words) => {
                let program = words.first().map(Path::new).and_then(Path::file_name);
                program.unwrap_or_default().to_string_lossy().into_owned()
            }
        }
    }

    /// Who gets what it is asked, as it follows the name.
    pub fn place(&self) -> String {
        match self {
            Self::Ollama(model) => match &model.place {
                ModelPlace::ThisComputer => "on this computer".into(),
                ModelPlace::Address(address) => format!("at {address}"),
                ModelPlace::Cloud(host) => format!("which sends it to {host}"),
            },
            Self::ClaudeCode(_) => "which sends it to Anthropic".into(),
            Self::Codex(_) => "which sends it to OpenAI".into(),
            Self::Command(_) => "your command in config.toml".into(),
        }
    }

    /// The tokens of its context, where it cuts what is longer without a word.
    pub fn context(&self) -> Option<usize> {
        match self {
            Self::Ollama(model) => Some(model.context),
            Self::ClaudeCode(_) | Self::Codex(_) | Self::Command(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ai_is_told_with_who_gets_the_question() {
        let model = |place| {
            AskedAi::Ollama(OllamaModel {
                name: "gemma4:12b".into(),
                address: "http://127.0.0.1:11434".into(),
                place,
                context: 8192,
            })
        };
        let command = |program: &str| AskedAi::Command(vec![program.into(), "-m".into()]);
        for (ai, told, context) in [
            (
                model(ModelPlace::ThisComputer),
                "gemma4:12b in Ollama, on this computer",
                Some(8192),
            ),
            (
                model(ModelPlace::Address("http://gpu.local:11434".into())),
                "gemma4:12b in Ollama, at http://gpu.local:11434",
                Some(8192),
            ),
            (
                model(ModelPlace::Cloud("ollama.com".into())),
                "gemma4:12b in Ollama, which sends it to ollama.com",
                Some(8192),
            ),
            (
                AskedAi::ClaudeCode("/opt/claude".into()),
                "Claude Code, which sends it to Anthropic",
                None,
            ),
            (
                AskedAi::Codex("/opt/codex".into()),
                "Codex, which sends it to OpenAI",
                None,
            ),
            (
                command("/opt/bin/llm"),
                "llm, your command in config.toml",
                None,
            ),
            (command("llm"), "llm, your command in config.toml", None),
        ] {
            assert_eq!(format!("{}, {}", ai.name(), ai.place()), told);
            assert_eq!(ai.context(), context);
        }
    }
}
