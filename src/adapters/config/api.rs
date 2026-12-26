//! `[api.<name>]`: the APIs `kurama api` calls, each with an `[auth.*]` source or the role of an AWS profile.
//!
//! ```toml
//! [api.github]
//! description = "GitHub REST API"
//! base_url = "https://api.github.com"
//! auth = "github"                       # default: the [auth.*] with the same name
//! headers = { Accept = "application/vnd.github+json", "X-GitHub-Api-Version" = "2022-11-28" }
//!
//! openapi = "https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json"
//!
//! [api.apigw-dev]
//! base_url = "https://abc123.execute-api.ap-northeast-1.amazonaws.com/prod"
//! aws_profile = "dev"                       # SigV4 with the profile's role credentials
//! # service = "execute-api"             # when the host does not name them
//! # region = "ap-northeast-1"           # (a custom domain); the CLI can override
//! openapi = "~/specs/member-api.yaml"   # a local file (absolute or ~), JSON or YAML
//! # openapi = "https://abc123.execute-api.ap-northeast-1.amazonaws.com/prod/openapi.json"
//! # openapi_auth = true                 # fetch it with the API's own credential: same origin as base_url
//! ```
//!
//! A `secrets` source puts values in the environment of a command and
//! authenticates no request, so an `[api.*]` that names it is refused.
//! `auth` and `aws_profile` are exclusive. An `[auth.*]` name that
//! is also an AWS profile name is a `CONFIG_INVALID` error when a command
//! resolves it. `openapi` names the OpenAPI 3.x / Swagger 2.0 description
//! `kurama api --ops`, `--describe`, operation targets and the explorer
//! use: a URL (cached under `~/.cache/kurama/openapi/`) or a file. With
//! `openapi_auth` the URL must be on the origin of `base_url`, the only
//! host the API's credential is sent to. `headers` go with every request
//! (`-H` replaces one of the same name); a header that carries a
//! credential, `Authorization` or the one the source names, is refused.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::AuthToml;
use crate::domain::functions::api_request::{diagnostic_origin, join_base_path};
use crate::domain::functions::operation_command::ApiArgument;
use crate::domain::functions::signing_target::SigningHint;
use crate::domain::types::api_spec::{GraphQlEndpoint, SpecFormat};
use crate::domain::types::base_url::{BaseUrl, check_base_url};
use crate::domain::types::oauth_client::{
    check_credential_url, check_http_url, check_no_user_info,
};
use crate::domain::types::{ApiHeaders, AuthKind};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiToml {
    #[serde(default)]
    pub description: Option<String>,
    pub base_url: String,
    /// The `[auth.*]` source; defaults to the one with the API's name, and
    /// to no authentication when there is none.
    #[serde(default)]
    pub auth: Option<String>,
    /// The AWS profile whose role credentials sign the requests (SigV4);
    /// exclusive with `auth`, and the same-name default of `auth` does not
    /// apply.
    #[serde(default)]
    pub aws_profile: Option<String>,
    /// The SigV4 service name and region when the host does not name them
    /// (a custom domain or an unsupported endpoint alias). Common dualstack,
    /// -fips and VPC forms are inferred. `aws_profile` only.
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    /// The OpenAPI / Swagger description: an http(s) URL or a file path
    /// (`~` allowed), JSON or YAML.
    #[serde(default)]
    pub openapi: Option<String>,
    /// A Google Discovery Document (`discovery#restDescription`): an
    /// http(s) URL or a file path, read like `openapi` and exclusive with it.
    #[serde(default)]
    pub discovery: Option<String>,
    /// The GraphQL endpoint's path under `base_url` (`/graphql`): its schema,
    /// by introspection with the API's credential, is the description.
    /// Exclusive with `openapi` and `discovery`.
    #[serde(default)]
    pub graphql: Option<String>,
    /// A saved introspection result (a file) read in place of introspecting
    /// the `graphql` endpoint, for a server that refuses introspection.
    #[serde(default)]
    pub graphql_schema: Option<String>,
    /// Fetch the `openapi` / `discovery` URL with the API's own credential (bearer token
    /// or SigV4); default: fetched without one.
    #[serde(default)]
    pub openapi_auth: bool,
    /// The longest response, and the longest description, that is read.
    #[serde(default)]
    pub max_response_bytes: Option<u64>,
    /// Sent with every request; checked as they are read.
    #[serde(default)]
    pub headers: ApiHeaders,
    /// `[api.<name>.agent]`: the `[agent]` rules replaced for this API.
    #[serde(default)]
    pub agent: Option<super::agent::ApiAgentToml>,
}

/// A validated `[api.<name>]`, or a description file opened by its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiProfile {
    /// The section's name, or the path as it was typed.
    pub name: String,
    pub description: Option<String>,
    pub base_url: BaseUrl,
    pub auth: Option<String>,
    pub aws_profile: Option<String>,
    /// `service` / `region` from the profile; `kurama api` puts
    /// `--service` / `--region` over them.
    pub signing: SigningHint,
    /// The description `openapi` or `discovery` names.
    pub spec: Option<ApiDescription>,
    pub headers: ApiHeaders,
    /// `max_response_bytes`, or `--max-bytes` over it.
    pub max_response_bytes: Option<u64>,
}

impl ApiProfile {
    /// The description file at `path`, which no section names: whatever the
    /// configuration says, no credential and no header goes with its
    /// requests. `base_url` is `--base-url`.
    pub fn of_file(path: &str, base_url: Option<&str>) -> Result<Self, String> {
        let base_url = match base_url {
            Some(url) => {
                check_base_url("--base-url", url)?;
                BaseUrl::Given(url.trim().to_owned())
            }
            None => BaseUrl::OfDescription,
        };
        Ok(Self {
            name: path.to_owned(),
            description: None,
            base_url,
            auth: None,
            aws_profile: None,
            signing: SigningHint::default(),
            spec: Some(ApiDescription {
                format: SpecFormat::ByContent,
                source: SpecSource::File(path.to_owned()),
                account: None,
                headers: ApiHeaders::default(),
            }),
            headers: ApiHeaders::default(),
            max_response_bytes: None,
        })
    }

    /// What names it on the command line of a repeated call.
    pub fn argument(&self) -> ApiArgument<'_> {
        ApiArgument {
            name: &self.name,
            base_url: self.base_url.option(),
        }
    }

    /// The key the description is configured under, for messages; `openapi`
    /// when there is none, which is what a person adds first, and `None` for
    /// a file opened by its path.
    pub fn spec_key(&self) -> Option<&'static str> {
        let Some(ApiDescription { format, source, .. }) = &self.spec else {
            return Some("openapi");
        };
        match (format, source) {
            (SpecFormat::OpenApi, _) => Some("openapi"),
            (SpecFormat::Discovery, _) => Some("discovery"),
            (SpecFormat::GraphQl(_), SpecSource::File(_)) => Some("graphql_schema"),
            (SpecFormat::GraphQl(_), SpecSource::Url(_)) => Some("graphql"),
            (SpecFormat::ByContent, _) => None,
        }
    }
}

/// An `[api.*]` description: the format its key names, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiDescription {
    pub format: SpecFormat,
    pub source: SpecSource,
    /// Whose credential fetches it, as the configuration names them: the
    /// `[auth.*]` section or the AWS profile's name. A cached copy belongs to
    /// that, whatever account is behind it now.
    /// `None` for a file and for a URL fetched without a credential.
    pub account: Option<String>,
    /// The `headers` of the API where it is fetched from the API's own origin:
    /// one of them can name the version that is described. None go elsewhere.
    pub headers: ApiHeaders,
}

impl ApiDescription {
    /// What its cached copy belongs to: the account and the headers it is
    /// fetched with; `None` for a copy that is the same for everyone.
    pub fn cache_owner(&self) -> Option<String> {
        let headers = self
            .headers
            .iter()
            .map(|(name, value)| format!("\n{}: {value}", name.to_ascii_lowercase()));
        let owner = Vec::from_iter(self.account.clone().into_iter().chain(headers));
        (!owner.is_empty()).then(|| owner.concat())
    }
}

/// Where an API description comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecSource {
    Url(String),
    /// As written in the configuration; `~` is expanded when it is read.
    File(String),
}

impl SpecSource {
    /// The value of `key` (`openapi`, `discovery`): a URL or a file path. No
    /// error repeats it, here and below: it can be an access link.
    pub fn parse(key: &str, text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.starts_with("http://") || text.starts_with("https://") {
            check_http_url(key, text)?;
            check_no_user_info(
                key,
                &url::Url::parse(text).expect("check_http_url parsed it"),
            )?;
            return Ok(Self::Url(text.to_string()));
        }
        // A relative path would depend on where kurama is run.
        if !(text.starts_with('/') || text == "~" || text.starts_with("~/")) {
            return Err(format!(
                "{key} must be an http(s) URL or an absolute file path (~ allowed)"
            ));
        }
        Ok(Self::File(text.to_string()))
    }
}

impl std::fmt::Display for SpecSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Url(url) => f.write_str(url),
            Self::File(path) => f.write_str(path),
        }
    }
}

/// Without the value, which can be a key pasted in place of the name.
fn names_no_source(sources: &BTreeMap<String, AuthToml>) -> String {
    let known: Vec<&str> = sources.keys().map(String::as_str).collect();
    match known.is_empty() {
        true => "auth names no [auth.*] section, and the file has none".to_owned(),
        false => format!(
            "auth names no [auth.*] section; there is {}",
            known.join(", ")
        ),
    }
}

impl ApiToml {
    /// The description `openapi`, `discovery` or `graphql` (with
    /// `graphql_schema`) names; at most one of the three.
    fn description_source(&self) -> Result<Option<ApiDescription>, String> {
        let named: Vec<&str> = [
            ("openapi", self.openapi.is_some()),
            ("discovery", self.discovery.is_some()),
            ("graphql", self.graphql.is_some()),
        ]
        .into_iter()
        .filter_map(|(key, set)| set.then_some(key))
        .collect();
        if let [first, second, ..] = named[..] {
            return Err(format!(
                "{first} and {second} are exclusive: keep one of them"
            ));
        }
        if self.graphql_schema.is_some() && self.graphql.is_none() {
            return Err(
                "graphql_schema needs graphql, the endpoint's path under base_url".to_string(),
            );
        }
        if let Some(path) = &self.graphql {
            if !path.starts_with('/') {
                return Err(
                    "graphql must be the endpoint's path under base_url, starting with '/'"
                        .to_string(),
                );
            }
            let source = match &self.graphql_schema {
                Some(file) => match SpecSource::parse("graphql_schema", file)? {
                    SpecSource::Url(_) => {
                        return Err(
                            "graphql_schema must be a file holding an introspection result"
                                .to_string(),
                        );
                    }
                    file => file,
                },
                None => SpecSource::Url(join_base_path(&self.base_url, path)),
            };
            return Ok(Some(ApiDescription {
                format: SpecFormat::GraphQl(GraphQlEndpoint { path: path.clone() }),
                source,
                account: None,
                headers: ApiHeaders::default(),
            }));
        }
        let (key, format, text) = match (&self.openapi, &self.discovery) {
            (Some(text), _) => ("openapi", SpecFormat::OpenApi, text),
            (None, Some(text)) => ("discovery", SpecFormat::Discovery, text),
            (None, None) => return Ok(None),
        };
        let source = SpecSource::parse(key, text)?;
        Ok(Some(ApiDescription {
            format,
            source,
            account: None,
            headers: ApiHeaders::default(),
        }))
    }

    pub fn typed(
        &self,
        name: &str,
        sources: &BTreeMap<String, AuthToml>,
    ) -> Result<ApiProfile, String> {
        check_base_url("base_url", &self.base_url)?;
        if let Some(agent) = &self.agent {
            agent.validate()?;
        }
        if self.max_response_bytes == Some(0) {
            return Err("max_response_bytes must be at least 1".to_string());
        }
        let auth = match (&self.auth, &self.aws_profile) {
            (Some(_), Some(_)) => {
                return Err("auth and aws_profile are exclusive: keep one of them".to_string());
            }
            (Some(reference), None) if sources.contains_key(reference) => Some(reference.clone()),
            (Some(_), None) => {
                return Err(names_no_source(sources));
            }
            (None, Some(_)) => None,
            (None, None) => sources.contains_key(name).then(|| name.to_string()),
        };
        if auth.is_some() || self.aws_profile.is_some() {
            check_credential_url("base_url", &self.base_url)?;
        }
        // Its values go to the environment of a command; no request carries
        // them, so an API that named it would be sent without a credential.
        if let Some(source) = auth.as_deref().filter(|source| {
            sources
                .get(*source)
                .is_some_and(|toml| toml.kind == AuthKind::Secrets)
        }) {
            return Err(format!(
                "[auth.{source}] is kind = \"secrets\", which authenticates no request: \
                 name a kind = \"oauth\" or \"token\" source in auth"
            ));
        }
        // The source puts its credential in this header and would replace
        // the configured value without a word.
        if let Some(header) = auth
            .as_ref()
            .and_then(|source| sources.get(source))
            .and_then(|source| source.header.as_deref())
            .filter(|header| self.headers.contains(header))
        {
            return Err(format!(
                "headers cannot set {header}: [auth.{}] sends its credential in it",
                auth.as_deref().unwrap_or_default()
            ));
        }
        if self.aws_profile.is_none() && (self.service.is_some() || self.region.is_some()) {
            return Err("service and region apply to aws_profile only".to_string());
        }
        let mut spec = self.description_source()?;
        if self.openapi_auth
            && let Some(ApiDescription {
                format: SpecFormat::GraphQl(_),
                ..
            }) = &spec
        {
            return Err(
                "openapi_auth applies to an openapi or discovery URL; graphql introspection always sends the API's credential"
                    .to_string(),
            );
        }
        // The credential and the headers go to the origin of base_url only, as
        // for a TARGET URL.
        let origin = |value: &str| url::Url::parse(value).ok().map(|url| url.origin());
        let is_own_origin = |spec_url: &str| origin(spec_url) == origin(&self.base_url);
        if self.openapi_auth {
            match spec.as_ref().map(|spec| &spec.source) {
                Some(SpecSource::Url(spec_url)) => {
                    if !is_own_origin(spec_url) {
                        return Err(format!(
                            "openapi_auth sends the credential with the description request, so the URL must be on the origin of base_url, {}; got {}",
                            diagnostic_origin(&self.base_url),
                            diagnostic_origin(spec_url)
                        ));
                    }
                }
                Some(SpecSource::File(_)) => {
                    return Err(
                        "openapi_auth applies to an openapi or discovery URL; a file is read as is"
                            .to_string(),
                    );
                }
                None => return Err("openapi_auth = true needs openapi or discovery".to_string()),
            }
        }
        // GraphQL introspection is authenticated on most servers, so it
        // always goes with the API's credential.
        if let Some(ApiDescription {
            format,
            source: SpecSource::Url(_),
            account,
            ..
        }) = &mut spec
            && (self.openapi_auth || matches!(format, SpecFormat::GraphQl(_)))
        {
            *account = match (&auth, &self.aws_profile) {
                (Some(source), _) => Some(sources[source].account(source)?),
                (None, Some(profile)) => Some(format!("aws_profile = {profile}")),
                (None, None) => None,
            };
        }
        if let Some(ApiDescription {
            source: SpecSource::Url(spec_url),
            headers,
            ..
        }) = &mut spec
            && is_own_origin(spec_url)
        {
            *headers = self.headers.clone();
        }
        Ok(ApiProfile {
            name: name.to_string(),
            description: self.description.clone(),
            base_url: BaseUrl::Configured(self.base_url.clone()),
            auth,
            aws_profile: self.aws_profile.clone(),
            signing: SigningHint {
                service: self.service.clone(),
                region: self.region.clone(),
            },
            spec,
            headers: self.headers.clone(),
            max_response_bytes: self.max_response_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::config::auth::tests::{GITHUB, SITE_LOGIN, auth};

    #[test]
    fn api_profiles_reference_auth_sources_by_name_or_implicitly() {
        let mut sources = BTreeMap::new();
        sources.insert("github".to_string(), auth(GITHUB));
        let explicit: ApiToml =
            toml::from_str("base_url = \"https://api.github.com\"\nauth = \"github\"\n").unwrap();
        assert_eq!(
            explicit.typed("gh", &sources).unwrap().auth.as_deref(),
            Some("github")
        );
        let implicit: ApiToml =
            toml::from_str("description = \"GitHub\"\nbase_url = \"https://api.github.com\"\n")
                .unwrap();
        let profile = implicit.typed("github", &sources).unwrap();
        assert_eq!(profile.auth.as_deref(), Some("github"));
        assert_eq!(profile.description.as_deref(), Some("GitHub"));
        let none: ApiToml = toml::from_str("base_url = \"https://example.com/v1\"\n").unwrap();
        assert!(none.typed("public", &sources).unwrap().auth.is_none());
        let dangling: ApiToml =
            toml::from_str("base_url = \"https://example.com\"\nauth = \"nope\"\n").unwrap();
        assert!(
            dangling
                .typed("x", &sources)
                .unwrap_err()
                .starts_with("auth names no [auth.*] section; there is ")
        );
        let bad_url: ApiToml = toml::from_str("base_url = \"api.github.com\"\n").unwrap();
        assert!(
            bad_url
                .typed("x", &sources)
                .unwrap_err()
                .contains("base_url")
        );
    }

    #[test]
    fn credentialed_apis_require_https_except_on_loopback() {
        let sources = BTreeMap::from([("github".to_string(), auth(GITHUB))]);
        for (name, setting) in [
            ("gh", "auth = 'github'"),
            ("github", ""),
            ("gateway", "aws_profile = 'dev'"),
        ] {
            let api: ApiToml =
                toml::from_str(&format!("base_url = 'http://example.com'\n{setting}")).unwrap();
            assert!(
                api.typed(name, &sources)
                    .unwrap_err()
                    .contains("base_url must be an https URL")
            );
            for url in [
                "http://127.0.0.1:9",
                "http://[::1]:9",
                "http://localhost",
                "https://example.com",
            ] {
                let api: ApiToml =
                    toml::from_str(&format!("base_url = '{url}'\n{setting}")).unwrap();
                assert!(api.typed(name, &sources).is_ok(), "{name} {url}");
            }
        }
        let invalid: ApiToml = toml::from_str("base_url = 'https://bad host'").unwrap();
        assert!(
            invalid
                .typed("github", &sources)
                .unwrap_err()
                .contains("base_url is not a URL")
        );
        for (url, reason) in [
            ("https://me:hunter2@example.com", "no user name or password"),
            ("https://example.com/v1?key=hunter2", "no query or fragment"),
            ("https://example.com/v1#hunter2", "no query or fragment"),
        ] {
            let api: ApiToml = toml::from_str(&format!("base_url = '{url}'")).unwrap();
            let message = api.typed("x", &BTreeMap::new()).unwrap_err();
            assert_eq!(message, format!("base_url must hold {reason}"));
        }
        let public: ApiToml = toml::from_str("base_url = 'http://example.com'").unwrap();
        assert!(public.typed("public", &sources).is_ok());
    }

    #[test]
    fn aws_profile_apis_sign_instead_of_using_a_source() {
        let mut sources = BTreeMap::new();
        sources.insert("apigw".to_string(), auth(GITHUB));
        let custom: ApiToml = toml::from_str(
            "base_url = \"https://api.example.com\"\naws_profile = \"kurama-real\"\nservice = \"execute-api\"\nregion = \"ap-northeast-1\"\n",
        )
        .unwrap();
        let profile = custom.typed("apigw", &sources).unwrap();
        assert_eq!(profile.aws_profile.as_deref(), Some("kurama-real"));
        assert_eq!(profile.auth, None, "the same-name source is not implied");
        assert_eq!(
            profile.signing,
            SigningHint {
                service: Some("execute-api".into()),
                region: Some("ap-northeast-1".into()),
            }
        );
        let inferred: ApiToml = toml::from_str(
            "base_url = \"https://abc.execute-api.ap-northeast-1.amazonaws.com/prod\"\naws_profile = \"kurama-real\"\n",
        )
        .unwrap();
        assert_eq!(
            inferred.typed("x", &sources).unwrap().signing,
            SigningHint::default()
        );
        let both: ApiToml = toml::from_str(
            "base_url = \"https://x\"\nauth = \"apigw\"\naws_profile = \"kurama-real\"\n",
        )
        .unwrap();
        assert_eq!(
            both.typed("x", &sources).unwrap_err(),
            "auth and aws_profile are exclusive: keep one of them"
        );
        let stray: ApiToml =
            toml::from_str("base_url = \"https://x\"\nregion = \"ap-northeast-1\"\n").unwrap();
        assert_eq!(
            stray.typed("x", &sources).unwrap_err(),
            "service and region apply to aws_profile only"
        );
    }

    #[test]
    fn the_longest_response_is_at_least_a_byte() {
        let limit = |line: &str| {
            let api: ApiToml =
                toml::from_str(&format!("base_url = \"https://x\"\n{line}")).unwrap();
            api.typed("x", &BTreeMap::new())
                .map(|profile| profile.max_response_bytes)
        };
        assert_eq!(limit("max_response_bytes = 1"), Ok(Some(1)));
        assert_eq!(limit(""), Ok(None));
        assert_eq!(
            limit("max_response_bytes = 0").unwrap_err(),
            "max_response_bytes must be at least 1"
        );
    }

    #[test]
    fn headers_are_kept_and_the_header_a_token_source_uses_is_refused() {
        let mut sources = BTreeMap::new();
        sources.insert(
            "example".to_string(),
            auth("kind = \"token\"\ntoken = \"op://Agent/x/y\"\nheader = \"xi-api-key\"\nformat = \"{token}\"\n"),
        );
        let section: ApiToml = toml::from_str(
            "base_url = \"https://x\"\nheaders = { Accept = \"application/vnd.x+json\" }\n",
        )
        .unwrap();
        let profile = section.typed("example", &sources).unwrap();
        assert_eq!(
            profile.headers.iter().collect::<Vec<_>>(),
            [("Accept", "application/vnd.x+json")]
        );
        let none: ApiToml = toml::from_str("base_url = \"https://x\"\n").unwrap();
        assert_eq!(
            none.typed("x", &sources).unwrap().headers,
            ApiHeaders::default()
        );
        let taken: ApiToml =
            toml::from_str("base_url = \"https://x\"\nheaders = { XI-API-KEY = \"k\" }\n").unwrap();
        assert_eq!(
            taken.typed("example", &sources).unwrap_err(),
            "headers cannot set xi-api-key: [auth.example] sends its credential in it"
        );
        let signed: ApiToml = toml::from_str(
            "base_url = \"https://x\"\naws_profile = \"dev\"\nheaders = { XI-API-KEY = \"k\" }\n",
        )
        .unwrap();
        assert!(
            signed.typed("example", &sources).is_ok(),
            "an aws_profile API uses no source"
        );
    }

    #[test]
    fn openapi_is_a_url_or_a_file_and_openapi_auth_needs_a_url() {
        let sources = BTreeMap::new();
        let url: ApiToml = toml::from_str(
            "base_url = \"https://api.github.com/v3\"\nopenapi = \"https://api.github.com/openapi.json\"\nopenapi_auth = true\n",
        )
        .unwrap();
        let profile = url.typed("github", &sources).unwrap();
        assert_eq!(
            profile.spec.clone().map(|spec| spec.source),
            Some(SpecSource::Url(
                "https://api.github.com/openapi.json".into()
            ))
        );
        let elsewhere: ApiToml = toml::from_str(
            "base_url = \"https://api.github.com\"\nopenapi = \"https://raw.githubusercontent.com/gh/api.json\"\n",
        )
        .unwrap();
        assert!(
            elsewhere.typed("github", &sources).unwrap().spec.is_some(),
            "another origin is fine without openapi_auth"
        );
        let file: ApiToml =
            toml::from_str("base_url = \"https://x\"\nopenapi = \"~/specs/internal.yaml\"\n")
                .unwrap();
        let profile = file.typed("internal", &sources).unwrap();
        assert_eq!(
            profile.spec.clone().map(|spec| spec.source),
            Some(SpecSource::File("~/specs/internal.yaml".into()))
        );
        assert_eq!(
            profile.spec.unwrap().source.to_string(),
            "~/specs/internal.yaml"
        );
        let none: ApiToml = toml::from_str("base_url = \"https://x\"\n").unwrap();
        assert_eq!(none.typed("x", &sources).unwrap().spec, None);

        for (toml, expected) in [
            (
                "base_url = \"https://x\"\nopenapi = \"\"\n",
                "openapi must be an http(s) URL or an absolute file path",
            ),
            (
                "base_url = \"https://x\"\nopenapi = \"ftp://x/spec.json\"\n",
                "openapi must be an http(s) URL or an absolute file path",
            ),
            (
                "base_url = \"https://x\"\nopenapi = \"~/spec.json\"\nopenapi_auth = true\n",
                "openapi_auth applies to an openapi or discovery URL",
            ),
            (
                "base_url = \"https://x\"\nopenapi_auth = true\n",
                "openapi_auth = true needs openapi",
            ),
            (
                "base_url = \"https://api.github.com\"\nopenapi = \"https://raw.githubusercontent.com/gh/api.json\"\nopenapi_auth = true\n",
                "must be on the origin of base_url, https://api.github.com; got https://raw.githubusercontent.com",
            ),
            (
                "base_url = \"https://x\"\nopenapi = \"specs/x.yaml\"\n",
                "openapi must be an http(s) URL or an absolute file path (~ allowed)",
            ),
        ] {
            let section: ApiToml = toml::from_str(toml).unwrap();
            let message = section.typed("x", &sources).unwrap_err();
            assert!(message.contains(expected), "{toml}: {message}");
        }
    }

    #[test]
    fn a_description_has_the_account_whose_credential_fetches_it() {
        let sources = BTreeMap::from([("gh".to_string(), auth(GITHUB))]);
        let account = |toml: &str| {
            toml::from_str::<ApiToml>(&format!("base_url = \"https://x\"\n{toml}"))
                .unwrap()
                .typed("x", &sources)
                .unwrap()
                .spec
                .unwrap()
                .account
        };
        let gh = Some(sources["gh"].account("gh").unwrap());
        for (toml, expected) in [
            (
                "auth = \"gh\"\nopenapi = \"https://x/a\"\nopenapi_auth = true",
                gh.clone(),
            ),
            ("auth = \"gh\"\ngraphql = \"/graphql\"", gh),
            (
                "aws_profile = \"dev\"\nopenapi = \"https://x/a\"\nopenapi_auth = true",
                Some("aws_profile = dev".to_owned()),
            ),
            ("auth = \"gh\"\nopenapi = \"https://x/a\"", None),
            (
                "auth = \"gh\"\ngraphql = \"/graphql\"\ngraphql_schema = \"/a.json\"",
                None,
            ),
            ("graphql = \"/graphql\"", None),
        ] {
            assert_eq!(account(toml), expected, "{toml}");
        }
    }

    /// The headers go to the origin of the API alone, and what comes back is
    /// kept for them: a header can name the version that is described.
    #[test]
    fn a_description_on_the_origin_of_the_api_is_fetched_with_its_headers() {
        let description = |toml: &str, version: &str| {
            let section: ApiToml = toml::from_str(&format!(
                "base_url = \"https://x/v1\"\n{toml}\nheaders = {{ X-Version = \"{version}\" }}\n"
            ))
            .unwrap();
            section.typed("x", &BTreeMap::new()).unwrap().spec.unwrap()
        };
        for (toml, is_sent) in [
            ("graphql = \"/graphql\"", true),
            ("openapi = \"https://x/openapi.json\"", true),
            ("discovery = \"https://x:443/discovery\"", true),
            ("openapi = \"https://y/openapi.json\"", false),
            ("openapi = \"http://x/openapi.json\"", false),
            ("openapi = \"/openapi.json\"", false),
        ] {
            let (one, two) = (description(toml, "1"), description(toml, "2"));
            assert_eq!(one.headers.contains("x-version"), is_sent, "{toml}");
            assert_eq!(one.cache_owner() != two.cache_owner(), is_sent, "{toml}");
        }
    }

    #[test]
    fn graphql_names_the_endpoint_and_graphql_schema_a_file_in_its_place() {
        let sources = BTreeMap::new();
        let typed = |toml: &str| {
            toml::from_str::<ApiToml>(toml)
                .unwrap()
                .typed("linear", &sources)
        };
        let endpoint = GraphQlEndpoint {
            path: "/graphql".into(),
        };
        assert_eq!(
            typed("base_url = \"https://api.linear.app/\"\ngraphql = \"/graphql\"\n")
                .unwrap()
                .spec,
            Some(ApiDescription {
                format: SpecFormat::GraphQl(endpoint.clone()),
                source: SpecSource::Url("https://api.linear.app/graphql".into()),
                account: None,
                headers: ApiHeaders::default(),
            }),
            "introspected at the endpoint under base_url"
        );
        let profile = typed(
            "base_url = \"https://api.linear.app\"\ngraphql = \"/graphql\"\ngraphql_schema = \"~/linear.json\"\n",
        )
        .unwrap();
        assert_eq!(
            profile.spec,
            Some(ApiDescription {
                format: SpecFormat::GraphQl(endpoint),
                source: SpecSource::File("~/linear.json".into()),
                account: None,
                headers: ApiHeaders::default(),
            })
        );
        assert_eq!(profile.spec_key(), Some("graphql_schema"));
        for (toml, expected) in [
            (
                "base_url = \"https://x\"\nopenapi = \"/a.json\"\ngraphql = \"/graphql\"\n",
                "openapi and graphql are exclusive",
            ),
            (
                "base_url = \"https://x\"\ngraphql = \"graphql\"\n",
                "graphql must be the endpoint's path under base_url, starting with '/'",
            ),
            (
                "base_url = \"https://x\"\ngraphql_schema = \"/s.json\"\n",
                "graphql_schema needs graphql",
            ),
            (
                "base_url = \"https://x\"\ngraphql = \"/graphql\"\ngraphql_schema = \"https://x/s.json\"\n",
                "graphql_schema must be a file",
            ),
            (
                "base_url = \"https://x\"\ngraphql = \"/graphql\"\nopenapi_auth = true\n",
                "graphql introspection always sends the API's credential",
            ),
        ] {
            let message = typed(toml).unwrap_err();
            assert!(message.contains(expected), "{toml}: {message}");
        }
    }

    #[test]
    fn discovery_names_a_discovery_document_and_excludes_openapi() {
        let sources = BTreeMap::new();
        let url = "https://sheets.googleapis.com/$discovery/rest?version=v4";
        let section: ApiToml = toml::from_str(&format!(
            "base_url = \"https://sheets.googleapis.com\"\ndiscovery = \"{url}\"\nopenapi_auth = true\n"
        ))
        .unwrap();
        let profile = section.typed("sheets", &sources).unwrap();
        assert_eq!(
            profile.spec,
            Some(ApiDescription {
                format: SpecFormat::Discovery,
                source: SpecSource::Url(url.into()),
                account: None,
                headers: ApiHeaders::default(),
            })
        );
        let file: ApiToml =
            toml::from_str("base_url = \"https://x\"\ndiscovery = \"~/sheets.json\"\n").unwrap();
        assert_eq!(
            file.typed("x", &sources).unwrap().spec.unwrap().format,
            SpecFormat::Discovery
        );
        for (toml, expected) in [
            (
                "base_url = \"https://x\"\nopenapi = \"/a.json\"\ndiscovery = \"/b.json\"\n",
                "openapi and discovery are exclusive",
            ),
            (
                "base_url = \"https://x\"\ndiscovery = \"b.json\"\n",
                "discovery must be an http(s) URL or an absolute file path",
            ),
        ] {
            let section: ApiToml = toml::from_str(toml).unwrap();
            let message = section.typed("x", &sources).unwrap_err();
            assert!(message.contains(expected), "{toml}: {message}");
        }
    }

    /// An API cannot use a secrets source, whether it names it or shares
    /// its name: the request would go without a credential.
    #[test]
    fn an_api_cannot_authenticate_with_a_secrets_source() {
        let sources = BTreeMap::from([("site".to_string(), auth(SITE_LOGIN))]);
        for toml in [
            "base_url = \"https://x\"\nauth = \"site\"\n",
            "base_url = \"https://x\"\n",
        ] {
            let section: ApiToml = toml::from_str(toml).unwrap();
            let message = section.typed("site", &sources).unwrap_err();
            assert!(
                message
                    .contains("[auth.site] is kind = \"secrets\", which authenticates no request"),
                "{toml}: {message}"
            );
        }
    }
}
