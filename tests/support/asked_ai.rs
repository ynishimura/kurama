//! The AIs of a scenario: `claude`, `codex` and a command of the person as programs that write down what they were started with, and an Ollama on the fake server.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The directory of the sandbox that is on PATH for them.
pub const DIRECTORY: &str = "ai";
pub const LOG: &str = "ai/calls.log";

/// What the fake Ollama has and says. Beside this model it has one that writes
/// no text.
#[derive(Clone)]
pub struct Ollama {
    pub model: &'static str,
    /// The tokens it has room for.
    pub context: u64,
    pub says: &'static str,
    /// The time that the list of its models takes.
    pub lists_after: Duration,
}

impl Ollama {
    pub fn saying(says: &'static str) -> Self {
        Self {
            model: "gemma4:12b",
            context: 131_072,
            says,
            lists_after: Duration::ZERO,
        }
    }

    pub async fn mount(&self, server: &MockServer) {
        const EMBEDS: &str = "nomic-embed-text:latest";
        let models = json!({"models": [{"name": EMBEDS}, {"name": self.model}]});
        let embeds = json!({"capabilities": ["embedding"]});
        let writes = json!({
            "capabilities": ["completion", "tools", "thinking"],
            "model_info": {"gemma4.context_length": self.context},
        });
        let said = json!({"response": self.says, "done": true, "done_reason": "stop"});
        let post = || Mock::given(method("POST"));
        let show = |model| {
            let asked = body_partial_json(json!({"model": model}));
            post().and(path("/ollama/api/show")).and(asked)
        };
        let tags = Mock::given(method("GET")).and(path("/ollama/api/tags"));
        for (mock, answer, after) in [
            (tags, models, self.lists_after),
            (show(EMBEDS), embeds, Duration::ZERO),
            (show(self.model), writes, Duration::ZERO),
        ] {
            let answer = ResponseTemplate::new(200).set_body_json(answer);
            let answer = answer.set_delay(after);
            mock.respond_with(answer).mount(server).await;
        }
        let answer = ResponseTemplate::new(200).set_body_json(said);
        let generate = post().and(path("/ollama/api/generate"));
        generate.respond_with(answer).mount(server).await;
    }
}

/// One start of a program, by itself.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AskedProgram {
    pub program: String,
    pub arguments: Vec<String>,
    pub variables: BTreeMap<String, String>,
    pub directory: String,
    /// What was in the directory.
    pub files: Vec<String>,
    pub prompt: String,
}

/// One request to the fake Ollama.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AskedOllama {
    pub path: String,
    pub body: Value,
}

impl AskedOllama {
    pub fn of(request: &wiremock::Request) -> Option<Self> {
        let path = request.url.path().strip_prefix("/ollama")?;
        Some(Self {
            path: path.to_owned(),
            body: serde_json::from_slice(&request.body).unwrap_or_default(),
        })
    }
}

/// Put `programs` into the sandbox, each with the shell script it answers with.
pub fn install(sandbox: &Path, programs: &[(&str, &str)]) {
    let directory = sandbox.join(DIRECTORY);
    std::fs::create_dir_all(&directory).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fakes/asked_ai");
    for (name, script) in programs {
        std::os::unix::fs::symlink(fake, directory.join(name)).unwrap();
        std::fs::write(directory.join(format!("{name}.sh")), script).unwrap();
    }
}
