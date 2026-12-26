//! Which API the first argument of `kurama api` names: an `[api.*]` section, or a description file by its path. What only a section has is refused here.

use crate::adapters::config::{ApiProfile, Config};
use crate::domain::functions::agent_policy::AgentPolicy;
use crate::domain::functions::found_file::is_description_path;
use crate::domain::types::api_spec::ApiSpec;
use crate::domain::types::approval::Answer;
use crate::ports::HttpRequest;
use crate::shell::agent_policy::{AgentDecision, AgentPolicyDenied, check_api_request};
use crate::shell::api_error::ApiError;
use crate::shell::approval::is_mcp_call;

/// The section called `name`, or the description file at that path with
/// `--base-url`.
pub fn resolve_api(
    config: &Config,
    name: &str,
    base_url: Option<&str>,
) -> Result<ApiProfile, ApiError> {
    match config.api_profile(name) {
        // The section's credential goes to its own base_url only.
        Some(_) if base_url.is_some() => Err(ApiError::ArgumentInvalid(format!(
            "--base-url applies to a description file; [api.{name}] has its own base_url"
        ))),
        Some(api) => Ok(api.clone()),
        None if is_description_path(name) => {
            ApiProfile::of_file(name, base_url).map_err(ApiError::ArgumentInvalid)
        }
        None => Err(ApiError::NotFound(name.to_owned())),
    }
}

/// The URL a request of `api` goes under, with the description when it was
/// read.
pub fn request_base_url(api: &ApiProfile, spec: Option<&ApiSpec>) -> Result<String, ApiError> {
    api.base_url
        .resolve(spec)
        .map(str::to_owned)
        .ok_or(ApiError::BaseUrlRequired)
}

/// An agent's run reads a description file but sends nothing to it: the
/// rules a person set are a section's, and nobody is asked without them.
pub fn check_sender(api: &ApiProfile, agent_run: bool) -> Result<(), ApiError> {
    if agent_run && !api.base_url.is_configured() {
        return Err(ApiError::SectionRequired);
    }
    Ok(())
}

/// What an agent's run of `request` would be told, by the checks that run
/// makes itself; `rules` are the ones it is held to.
pub fn decide_for_agent(
    api: &ApiProfile,
    rules: Option<&AgentPolicy>,
    request: &HttpRequest,
) -> AgentDecision {
    if let Err(refused) = check_sender(api, true) {
        return AgentDecision::Refused(refused.to_string());
    }
    match check_api_request(rules, request) {
        Ok(()) => AgentDecision::Allowed,
        Err(AgentPolicyDenied { why, .. }) if is_mcp_call() => {
            AgentDecision::Refused(format!("{why}; {}", Answer::Mcp.reason()))
        }
        Err(AgentPolicyDenied { why, .. }) => AgentDecision::NeedsApproval(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::base_url::BaseUrl;

    fn config() -> Config {
        Config::parse(
            "[auth.pets]\nkind = \"token\"\ntoken = \"op://v/i/f\"\n\
             [api.pets]\nbase_url = \"https://pets.example\"\nheaders = { X-Team = \"core\" }\n\
             [api.\"pets.yaml\"]\nbase_url = \"https://named.example\"\n",
        )
        .unwrap()
    }

    #[test]
    fn a_section_keeps_its_name_and_any_other_path_is_a_file() {
        for (name, is_file) in [
            ("pets", false),
            ("pets.yaml", false),
            ("./pets.yaml", true),
            ("openapi.JSON", true),
            ("specs/pets", true),
        ] {
            let api = resolve_api(&config(), name, None).unwrap();
            assert_eq!(api.name, name);
            assert_eq!(api.base_url == BaseUrl::OfDescription, is_file, "{name}");
        }
        for name in ["pet", "openapi", "pets.toml"] {
            assert!(
                matches!(resolve_api(&config(), name, None), Err(ApiError::NotFound(missing)) if missing == name),
                "{name}"
            );
        }
    }

    #[test]
    fn base_url_is_for_a_file_and_is_checked() {
        let given = |name| resolve_api(&config(), name, Some("https://x.example/v1"));
        assert_eq!(
            given("a.yaml").unwrap().base_url,
            BaseUrl::Given("https://x.example/v1".into())
        );
        assert!(matches!(
            given("pets").unwrap_err(),
            ApiError::ArgumentInvalid(message) if message.contains("[api.pets] has its own base_url")
        ));
        assert!(matches!(
            resolve_api(&config(), "a.yaml", Some("x.example")).unwrap_err(),
            ApiError::ArgumentInvalid(message) if message.starts_with("--base-url ")
        ));
    }

    #[test]
    fn only_a_section_takes_an_agents_request() {
        let section = resolve_api(&config(), "pets", None).unwrap();
        let file = resolve_api(&config(), "a.yaml", None).unwrap();
        assert!(check_sender(&section, true).is_ok());
        assert!(check_sender(&file, false).is_ok());
        assert!(matches!(
            check_sender(&file, true),
            Err(ApiError::SectionRequired)
        ));
    }
}
