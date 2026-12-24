//! What is done with a key a person pasted for a preset: the preset's first read is sent with it while it is kept nowhere, and then it is kept and the sections that name it are written. `kurama preset setup` and the home screen's dialog share it.

use std::sync::Arc;

use anyhow::{Context, Result};

use crate::adapters::config::writer::{ConfigFile, Validated};
use crate::adapters::config::{ApiProfile, Config};
use crate::adapters::pasted_keys;
use crate::domain::functions::api_request::{join_base_path, with_default_headers, with_headers};
use crate::domain::types::preset::{AuthPresetKind, Preset};
use crate::domain::types::{HttpRequest, Secret};
use crate::ports::HttpResponse;
use crate::shell::api_runtime::{ApiRuntime, ApiRuntimeOptions};
use crate::shell::audit::{note_request, note_status};
use crate::shell::cli::commands::api::http_error;

/// What the provider said of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// It answered the first read with this HTTP status.
    Works(u16),
    /// Nothing could try it.
    Untried,
    /// It did not take the key: a sentence for the person who pasted it.
    Refused(String),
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

/// The host a key is tried at, or `None` where nothing can try it: the
/// example is no plain read, or the key is the client secret of a grant.
pub fn proving_host(preset: &Preset, api: &ApiProfile) -> Option<String> {
    let AuthPresetKind::Token { .. } = preset.auth.kind else {
        return None;
    };
    let url = url::Url::parse(&first_read(preset, api)?.url).ok()?;
    url.host_str().map(str::to_owned)
}

/// Send the first read of `[api.<api>]` in `config` with `key` for its
/// `[auth.*]`. No answer, or one that says nothing of the key, is an error.
pub async fn try_key(
    preset: &'static Preset,
    config: Config,
    api: &str,
    key: Secret,
) -> Result<Proof> {
    let api = config
        .api_profile(api)
        .cloned()
        .with_context(|| format!("no [api.{api}]"))?;
    let (Some(host), Some(request), Some((_, secret))) = (
        proving_host(preset, &api),
        first_read(preset, &api),
        preset.secret_input(),
    ) else {
        return Ok(Proof::Untried);
    };
    let noun = secret.noun;
    let options = ApiRuntimeOptions {
        untried_key: api.auth.clone().map(|auth| (auth, key)),
        ..ApiRuntimeOptions::default()
    };
    let sent = async {
        let runtime = ApiRuntime::from_config(Arc::new(config), options)?;
        note_request(&request.method, None);
        let response = runtime.call(&api, request).await?;
        note_status(response.status);
        anyhow::Ok(response)
    };
    let kept_nothing = || format!("the {noun} could not be tried, and nothing was kept");
    let response = sent.await.with_context(kept_nothing)?;
    let why = match response.status {
        401 => "",
        403 => ", or lets it do too little",
        200..300 if !says_not_ok(&response) => return Ok(Proof::Works(response.status)),
        200..300 => "",
        _ => return Err(http_error(&response)).with_context(kept_nothing),
    };
    Ok(Proof::Refused(format!(
        "{host} refused that {noun} (HTTP {}){why}; it was not kept.",
        response.status
    )))
}

/// Keep `key` for `[auth.<auth>]` and write the sections that name it: both
/// or neither.
pub fn keep_key(auth: &str, key: &Secret, file: &ConfigFile, sections: Validated) -> Result<()> {
    pasted_keys::store(auth, key)?;
    let saved = file.save(sections);
    if saved.is_err() {
        pasted_keys::remove(auth)?;
    }
    Ok(saved?)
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
        let config = Config::parse(toml).unwrap();
        let api = config.api_profile("x").unwrap();
        let host = |id| proving_host(find_preset(id).unwrap(), api);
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
