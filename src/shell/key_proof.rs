//! What is done with a key a person pasted for a preset: the preset's first read is sent with it while it is kept nowhere, and then it is kept and the sections that name it are written. `kurama preset setup` and the home screen's dialog share it.

use std::sync::Arc;

use anyhow::Result;

use crate::adapters::config::writer::{ConfigFile, Validated};
use crate::adapters::config::{ApiProfile, Config};
use crate::adapters::pasted_keys;
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::api_request::{join_base_path, with_default_headers, with_headers};
use crate::domain::types::preset::{AuthPresetKind, Preset};
use crate::domain::types::{HttpRequest, Secret};
use crate::ports::HttpResponse;
use crate::shell::agent_policy::check_api_request;
use crate::shell::api_runtime::{ApiRuntime, ApiRuntimeOptions};
use crate::shell::audit::note_request;
use crate::shell::cli::commands::api::send_request;

/// What the provider said of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// It answered the first read with this HTTP status.
    Works(u16),
    /// It knows the key and does not let it do that read (HTTP 403), as with
    /// one that a person gave few permissions: a sentence that says so.
    Limited(String),
    /// It did not take the key: a sentence for the person who pasted it.
    Refused(String),
}

/// Neither: no answer, or one that says nothing of the key.
#[derive(Debug, thiserror::Error)]
#[error("the {noun} could not be tried, and nothing was kept")]
pub struct KeyNotTried {
    noun: &'static str,
    command: String,
}

impl KeyNotTried {
    pub fn hint(&self) -> String {
        let Self { noun, command } = self;
        format!(
            "run `{command}` to try it again, or `{command} --offline` to keep the {noun} without trying it"
        )
    }
}

/// How a key is tried before it is kept.
#[derive(Clone)]
pub struct Trial {
    noun: &'static str,
    host: String,
    api: ApiProfile,
    config: Config,
    /// The path of `read`, as a person types it.
    example: &'static str,
    read: HttpRequest,
    /// The setup's command, for what a person does next.
    command: String,
}

impl Trial {
    /// The first read of `[api.<api>]` in `config`. `None` where nothing can
    /// try the key: the preset's example is no plain read, or the key is the
    /// client secret of a grant.
    pub fn plan(preset: &Preset, config: Config, api: &str, command: String) -> Option<Self> {
        let AuthPresetKind::Token { .. } = preset.auth.kind else {
            return None;
        };
        let (_, secret) = preset.secret_input()?;
        let api = config.api_profile(api)?.clone();
        let read = first_read(preset, &api)?;
        Some(Self {
            noun: secret.noun,
            host: url::Url::parse(&read.url).ok()?.host_str()?.to_owned(),
            api,
            config,
            example: preset.api.example,
            read,
            command,
        })
    }

    /// Who gets the key.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub async fn run(self, key: Secret) -> Result<Proof> {
        let Self {
            noun,
            host,
            api,
            config,
            example,
            read,
            command,
        } = self;
        let method = read.method.clone();
        let options = ApiRuntimeOptions {
            untried_key: api.auth.clone().map(|auth| (auth, key)),
            ..ApiRuntimeOptions::default()
        };
        let runtime = ApiRuntime::from_config(Arc::new(config), options)?;
        let not_tried = KeyNotTried {
            noun,
            command: command.clone(),
        };
        // A person pasted the key, so no agent's policy is asked.
        let response = match send_first_read(&runtime, &api, None, read).await {
            Ok(response) => response,
            Err(error) => return Err(error.context(not_tried)),
        };
        Ok(match response.status {
            403 => Proof::Limited(format!(
                "{host} knows the {noun}, which may not do {method} {example} (HTTP 403)"
            )),
            status @ 200..300 if !says_not_ok(&response) => Proof::Works(status),
            status @ (401 | 200..300) => Proof::Refused(format!(
                "{host} refused that {noun} (HTTP {status}); nothing was changed. Some providers \
                 refuse one with few permissions like this: `{command} --offline` keeps a {noun} \
                 untried."
            )),
            _ => {
                let error = runtime.http_error(&api, &response);
                return Err(anyhow::Error::from(error).context(not_tried));
            }
        })
    }
}

/// The preset's example as a GET, when it is a plain path.
pub fn first_read(preset: &Preset, api: &ApiProfile) -> Option<HttpRequest> {
    let path = preset.api.example;
    (path.starts_with('/') && !path.contains(char::is_whitespace)).then(|| {
        with_default_headers(with_headers(
            HttpRequest::new("GET", join_base_path(&api.base_url.to_string(), path)),
            api.headers.iter(),
        ))
    })
}

/// Send `read` as `kurama api` does: held to the policy, and audited.
pub async fn send_first_read(
    runtime: &ApiRuntime,
    api: &ApiProfile,
    policy: Option<&AgentPolicy>,
    read: HttpRequest,
) -> Result<HttpResponse> {
    check_api_request(policy, &read)?;
    note_request(&read.method, None);
    send_request(runtime, api, false, read).await
}

/// Before a key is pasted where another one is.
pub fn say_replaced(noun: &str, name: &str) -> String {
    format!("A {noun} is kept for '{name}' already; the one you paste takes its place.")
}

/// Keep `key` for `[auth.<auth>]` and write the sections that name it: both or
/// neither, and then the key that was there before is there again, so one that
/// cannot be read is not replaced. A setup that was slower than another one
/// finds the file changed, and stores nothing.
pub fn keep_key(auth: &str, key: &Secret, file: &ConfigFile, sections: Validated) -> Result<()> {
    let file = file.lock()?;
    let before = pasted_keys::find(auth)?;
    pasted_keys::store(auth, key)?;
    let written = file.write(sections);
    if written.is_err() {
        match before {
            Some(before) => pasted_keys::store(auth, &before)?,
            None => pasted_keys::remove(auth)?,
        }
    }
    Ok(written?)
}

/// Slack answers a key it refuses with 200 and `"ok": false`.
fn says_not_ok(response: &HttpResponse) -> bool {
    serde_json::from_slice::<serde_json::Value>(&response.body)
        .is_ok_and(|body| body.get("ok") == Some(&serde_json::Value::Bool(false)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::preset::find_preset;

    #[test]
    fn a_key_is_tried_at_the_host_of_its_section_or_nowhere() {
        let toml = "[api.x]\nbase_url = \"https://api.example.com/v1\"\n";
        let host = |id| {
            let config = Config::parse(toml).unwrap();
            let trial = Trial::plan(find_preset(id).unwrap(), config, "x", String::new());
            trial.map(|trial| trial.host().to_owned())
        };
        assert_eq!(host("github").as_deref(), Some("api.example.com"));
        // A GraphQL document, and the client secret of a grant.
        for untried in ["linear", "zendesk"] {
            assert_eq!(host(untried), None, "{untried}");
        }
    }

    #[test]
    fn a_refusal_with_http_200_is_told_from_an_answer() {
        for (body, refused) in [
            (r#"{"ok":false,"error":"invalid_auth"}"#, true),
            (r#"{"ok":true}"#, false),
            (r#"{"login":"octocat"}"#, false),
            ("no JSON", false),
        ] {
            let response = HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: body.into(),
            };
            assert_eq!(says_not_ok(&response), refused, "{body}");
        }
    }
}
