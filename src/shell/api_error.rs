//! `ApiError`: the failures of `kurama api` that are not OAuth failures, and
//! the text each one prints.

use std::path::Path;

use crate::adapters::config::ApiProfile;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::operation_request::OperationRequestError;
use crate::domain::types::api_spec::SpecFormat;
use crate::ports::HttpError;
use crate::shell::agent_policy::AgentPolicyDenied;

/// Failures of `kurama api` that are not OAuth failures.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("API not found: {0}")]
    NotFound(String),
    #[error("TARGET is required: a path such as /user, a URL, or `METHOD /path`")]
    TargetRequired,
    #[error("{0}")]
    ArgumentInvalid(String),
    /// The API answered with a status outside 2xx.
    #[error("HTTP {status}{}", format_reason(.reason))]
    HttpStatus {
        status: u16,
        reason: String,
        refused_key: Option<RefusedKey>,
        /// For a 404 of a path that was typed, the API whose description lists
        /// the paths there are.
        described: Option<String>,
        unprinted: Option<Unprinted>,
    },
    #[error("request failed")]
    RequestFailed(#[source] HttpError),
    /// A 2xx answer to `--pages` that has no place in the one list.
    #[error("the response body is not JSON that can go into one list: {reason}")]
    PageUnusable {
        reason: String,
        unprinted: Option<Unprinted>,
    },
    /// They are held until the last one is there.
    #[error("the pages together are longer than the limit of {limit} bytes")]
    PagesTooLong { limit: u64 },
    /// `--output PATH` could not be written; whatever was at the path is
    /// left as it was.
    #[error("cannot write the response body to {path}")]
    OutputFailed {
        path: String,
        /// What the API answered, unless the path was refused before the call.
        status: Option<u16>,
        #[source]
        source: std::io::Error,
    },
    /// Neither the profile, the host nor the AWS profile say what to sign
    /// for; `api` names the `[api.*]` section for the hint.
    #[error("[api.{api}] {message}")]
    SigningTargetRequired { api: String, message: String },
    /// A request to a description file that names no server, without
    /// `--base-url`.
    #[error("the API description names no absolute server URL to send the request to")]
    BaseUrlRequired,
    /// An agent's request to a description file: only a section has a policy.
    #[error("an agent's run sends requests to an [api.*] section, not to a description file")]
    SectionRequired,
    /// `--ops`, `--describe`, `--refresh-spec`, an operation target or the
    /// explorer on an API without `openapi`.
    #[error("[api.{api}] has no openapi description; {needed} needs one")]
    SpecRequired { api: String, needed: String },
    /// The description could not be read or fetched (and nothing is cached).
    #[error("cannot load the API description {location}: {message}")]
    SpecUnavailable {
        api: String,
        /// The `[api.*]` key the description is configured under; `None` for
        /// a file opened by its path.
        key: Option<&'static str>,
        location: String,
        message: String,
        refused_key: Option<RefusedKey>,
    },
    /// A dry run found no cached copy of a description that is fetched with
    /// the API's credential (`openapi_auth`), and a dry run uses none.
    #[error(
        "the API description {location} is fetched with the API's credential (openapi_auth) and a dry run uses none; no copy is cached"
    )]
    SpecNeedsCredential { api: String, location: String },
    /// An agent's operation the policy cannot be asked about: only a
    /// description fetched with the credential says its method and path.
    #[error(
        "the [agent] policy cannot decide on an operation that no cached API description has, and fetching one takes the API's credential"
    )]
    OperationUndecided { api: String },
    /// An agent's operationId the policy refuses at the method and path a
    /// cached description gives it, which the API may have moved since.
    #[error("{denied}")]
    CachedOperationDenied {
        api: String,
        denied: AgentPolicyDenied,
    },
    /// The description parsed or normalized with an error.
    #[error("the API description {location} is not usable: {message}")]
    SpecInvalid {
        api: String,
        /// As in `SpecUnavailable`.
        key: Option<&'static str>,
        location: String,
        message: String,
    },
    /// No operation of the description matches the TARGET.
    #[error("operation {target:?} is not in the API description{}", format_candidates(.candidates))]
    OperationNotFound {
        api: String,
        target: String,
        candidates: Vec<String>,
    },
    /// The `-P` parameters or the body do not fit the operation.
    #[error("{error}")]
    OperationInput {
        api: String,
        /// The `--base-url` the call was given.
        base_url: Option<String>,
        error: OperationRequestError,
    },
    /// A `multipart/*` body whose `Content-Type` does not say what separates
    /// its parts, which no API can read.
    #[error("a {media_type} body needs the boundary of its parts in Content-Type")]
    BoundaryRequired { media_type: String },
    /// A GraphQL endpoint answered the introspection query with errors only.
    #[error("the GraphQL endpoint {location} refuses introspection: {message}")]
    IntrospectionRefused {
        api: String,
        location: String,
        message: String,
    },
    /// A GraphQL operation was answered with errors.
    #[error("the GraphQL answer carries errors")]
    GraphQl { unprinted: Option<Unprinted> },
}

/// Around the refusal of input by a cached description, which can be older than
/// the API is; the API's name is for the command that fetches a new one.
#[derive(Debug, thiserror::Error)]
#[error("the cached API description refuses this call")]
pub struct RefusedByCopy(pub String);

/// The `[auth.*]` whose key a person pasted, for a remote side that refused it
/// (HTTP 401): only another one helps, and `kurama login` keeps the one it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedKey(pub String);

impl RefusedKey {
    pub fn hint(&self) -> String {
        format!(
            "run `kurama login {} --force` in a terminal and paste another key: this one was refused",
            shell_quote(&self.0)
        )
    }
}

/// What the API answered to a call that failed, and stdout does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unprinted {
    /// The call changes nothing, and a second one has the answer.
    Read,
    /// A second call could do again what the first did.
    Write,
}

impl Unprinted {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Read => {
                "the same command with --include, and without --jq, --shape, --sample or --output, prints what the API answered"
            }
            Self::Write => {
                "the API got this request: find out what it changed before you send it again. With --json, and without --jq, a call prints what the API answers, also when it fails"
            }
        }
    }
}

impl ApiError {
    pub fn refused_key(&self) -> Option<&RefusedKey> {
        match self {
            Self::HttpStatus { refused_key, .. } | Self::SpecUnavailable { refused_key, .. } => {
                refused_key.as_ref()
            }
            Self::NotFound(_)
            | Self::TargetRequired
            | Self::ArgumentInvalid(_)
            | Self::RequestFailed(_)
            | Self::PageUnusable { .. }
            | Self::PagesTooLong { .. }
            | Self::OutputFailed { .. }
            | Self::SigningTargetRequired { .. }
            | Self::BaseUrlRequired
            | Self::SectionRequired
            | Self::SpecRequired { .. }
            | Self::SpecNeedsCredential { .. }
            | Self::OperationUndecided { .. }
            | Self::CachedOperationDenied { .. }
            | Self::SpecInvalid { .. }
            | Self::OperationNotFound { .. }
            | Self::OperationInput { .. }
            | Self::BoundaryRequired { .. }
            | Self::IntrospectionRefused { .. }
            | Self::GraphQl { .. } => None,
        }
    }

    /// The `[api.*]` section or the description file the failure names, when
    /// it names one.
    pub fn api(&self) -> Option<&str> {
        match self {
            Self::SigningTargetRequired { api, .. }
            | Self::SpecRequired { api, .. }
            | Self::SpecUnavailable { api, .. }
            | Self::SpecNeedsCredential { api, .. }
            | Self::OperationUndecided { api }
            | Self::CachedOperationDenied { api, .. }
            | Self::SpecInvalid { api, .. }
            | Self::OperationNotFound { api, .. }
            | Self::OperationInput { api, .. }
            | Self::IntrospectionRefused { api, .. } => Some(api),
            Self::HttpStatus { described, .. } => described.as_deref(),
            Self::NotFound(_)
            | Self::TargetRequired
            | Self::ArgumentInvalid(_)
            | Self::BoundaryRequired { .. }
            | Self::BaseUrlRequired
            | Self::SectionRequired
            | Self::RequestFailed(_)
            | Self::PageUnusable { .. }
            | Self::PagesTooLong { .. }
            | Self::OutputFailed { .. }
            | Self::GraphQl { .. } => None,
        }
    }
}

impl ApiError {
    /// The operation whose parameter or body is missing.
    pub fn operation(&self) -> Option<&str> {
        match self {
            Self::OperationInput {
                error: OperationRequestError::Missing { operation, .. },
                ..
            } => Some(operation),
            _ => None,
        }
    }

    /// The failure of a request to a path that was typed, which can be a guess:
    /// one of an operation, of a `Link` or of kurama's own is none.
    pub fn of_typed_path(mut self, api: &ApiProfile) -> Self {
        if let Self::HttpStatus {
            status: 404,
            described,
            ..
        } = &mut self
            && let Some(spec) = &api.spec
            && !matches!(spec.format, SpecFormat::GraphQl(_))
        {
            *described = Some(api.name.clone());
        }
        self
    }

    /// The failure of a call of `kurama api`, whose answer is not on stdout.
    pub fn with_unprinted(mut self, answer: Option<Unprinted>) -> Self {
        if let Self::HttpStatus { unprinted, .. } = &mut self {
            *unprinted = answer;
        }
        self
    }

    /// How to see what the API answered, where it is not on stdout.
    pub fn unprinted(&self) -> Option<Unprinted> {
        match self {
            Self::HttpStatus { unprinted, .. }
            | Self::PageUnusable { unprinted, .. }
            | Self::GraphQl { unprinted } => *unprinted,
            _ => None,
        }
    }

    /// The failure with the path a person named.
    pub fn output_failed(path: &Path, status: Option<u16>, source: std::io::Error) -> Self {
        Self::OutputFailed {
            path: path.display().to_string(),
            status,
            source,
        }
    }

    /// What to do about an argument kurama refused, when the message does not
    /// say it.
    pub fn argument_hint(&self) -> Option<String> {
        let hint = match self {
            Self::OperationInput {
                api,
                base_url,
                error: OperationRequestError::InvalidQueryValue { target, .. },
            } => {
                let base_url = base_url
                    .iter()
                    .map(|url| format!(" --base-url {}", shell_quote(url)));
                return Some(format!(
                    "write the query yourself: kurama api {} {}{}",
                    shell_quote(api),
                    shell_quote(target),
                    base_url.collect::<String>()
                ));
            }
            Self::BaseUrlRequired => {
                "pass --base-url URL, the address the paths of the description are under"
            }
            Self::SectionRequired => {
                "`kurama status --only api --json` lists the sections; a person adds one, with base_url and openapi, to config.toml"
            }
            Self::BoundaryRequired { media_type } => {
                return Some(format!(
                    "name the one that the body is written with: -H 'Content-Type: {media_type}; boundary=<boundary>'"
                ));
            }
            _ => return None,
        };
        Some(hint.to_owned())
    }
}

fn format_candidates(candidates: &[String]) -> String {
    if candidates.is_empty() {
        String::new()
    } else {
        format!("; did you mean {}?", candidates.join(", "))
    }
}

fn format_reason(reason: &str) -> String {
    if reason.is_empty() {
        String::new()
    } else {
        format!(" {reason}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_operation_names_the_candidates_only_when_there_are_any() {
        let error = |candidates: Vec<String>| {
            ApiError::OperationNotFound {
                api: "pets".into(),
                target: "pets/creat".into(),
                candidates,
            }
            .to_string()
        };
        assert_eq!(
            error(vec!["pets/create".into(), "pets/get".into()]),
            r#"operation "pets/creat" is not in the API description; did you mean pets/create, pets/get?"#
        );
        assert_eq!(
            error(vec![]),
            r#"operation "pets/creat" is not in the API description"#
        );
    }
}
