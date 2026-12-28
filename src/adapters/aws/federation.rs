//! AWS console sign-in through the federation endpoint: role credentials in,
//! a console URL out. Building the URL and the session document is pure and
//! lives in `domain::functions::federation`; this file makes the HTTP call.

use super::config_builder::SILENCE;
use crate::adapters::config::constants::aws::FEDERATION_ENDPOINT;
use crate::domain::functions::federation::{build_console_url, build_session_credentials};
use serde::Deserialize;
use url::Url;

/// Why the federation endpoint gave no sign-in token.
#[derive(Debug, thiserror::Error)]
pub enum FederationError {
    #[error("Federation request failed: {0}")]
    RequestFailed(String),

    #[error("Invalid response: {0}")]
    InvalidResponse(String),

    #[error("Network error: {0}")]
    NetworkError(String),
}

/// The endpoint's answer; the token is a credential, so `Debug` hides it.
#[derive(Deserialize)]
struct FederationToken {
    #[serde(rename = "SigninToken")]
    signin_token: String,
}

impl std::fmt::Debug for FederationToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FederationToken")
            .field("signin_token", &"[REDACTED]")
            .finish()
    }
}

pub struct FederationService {
    client: reqwest::Client,
    endpoint: String,
}

/// Where the role credentials are sent for a sign-in token: AWS, in every
/// build that ships. Only a `test-fakes` build reads
/// `KURAMA_FEDERATION_ENDPOINT`, so runtime scenarios can point the request
/// at a local fake and no environment can point a person's at another host.
fn endpoint() -> String {
    #[cfg(feature = "test-fakes")]
    if let Ok(endpoint) = std::env::var("KURAMA_FEDERATION_ENDPOINT") {
        return endpoint;
    }
    FEDERATION_ENDPOINT.to_string()
}

impl FederationService {
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(SILENCE)
                .build()
                .expect("TLS and the resolver of the system start"),
            endpoint: endpoint(),
        }
    }

    /// The console URL that signs in with these role credentials, in the
    /// region of the profile. The console stays open as long as they last: the
    /// request asks for no other time.
    pub async fn console_url(
        &self,
        access_key_id: &str,
        secret_access_key: &str,
        session_token: &str,
        region: Option<&str>,
    ) -> Result<String, FederationError> {
        let session = build_session_credentials(access_key_id, secret_access_key, session_token);
        let params = [
            ("Action", "getSigninToken"),
            ("SessionType", "json"),
            ("Session", &session.to_string()),
        ];
        let url = Url::parse_with_params(&self.endpoint, &params)
            .map_err(|error| FederationError::NetworkError(error.to_string()))?;

        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| FederationError::NetworkError(describe(e)))?;

        if !response.status().is_success() {
            return Err(FederationError::RequestFailed(format!(
                "Federation request failed with status: {}",
                response.status()
            )));
        }

        let body = response
            .bytes()
            .await
            .map_err(|e| FederationError::InvalidResponse(describe(e)))?;
        // The parser's own message can quote the answer, which holds the token.
        let token: FederationToken = serde_json::from_slice(&body)
            .map_err(|_| FederationError::InvalidResponse("it has no sign-in token".into()))?;
        Ok(build_console_url(&token.signin_token, region))
    }
}

/// The request URL carries the role credentials in `Session`, so an error
/// loses its URL before it becomes a message.
fn describe(error: reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("no answer within {} seconds", SILENCE.as_secs());
    }
    error.without_url().to_string()
}

impl Default for FederationService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn the_request_names_no_lifetime() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_string(r#"{"SigninToken":"t"}"#),
            )
            .mount(&server)
            .await;
        let service = FederationService {
            endpoint: server.uri(),
            ..FederationService::new()
        };
        service
            .console_url("ASIAKEY", "s", "t", None)
            .await
            .unwrap();
        let request = &server.received_requests().await.unwrap()[0];
        let names: Vec<_> = request.url.query_pairs().map(|(name, _)| name).collect();
        assert_eq!(names, ["Action", "SessionType", "Session"]);
    }

    #[tokio::test]
    async fn an_answer_without_a_token_is_not_repeated() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string(r#""a-token""#))
            .mount(&server)
            .await;
        let service = FederationService {
            endpoint: server.uri(),
            ..FederationService::new()
        };
        let error = service.console_url("ASIAKEY", "s", "t", None).await;
        assert_eq!(
            error.unwrap_err().to_string(),
            "Invalid response: it has no sign-in token"
        );
    }

    /// The clock is paused, so it jumps to the next limit when nothing moves.
    #[tokio::test(start_paused = true)]
    async fn an_endpoint_that_does_not_answer_ends_the_request() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = FederationService {
            endpoint: format!("http://{}/federation", silent.local_addr().unwrap()),
            ..FederationService::new()
        };
        let request = service.console_url("ASIAKEY", "a-secret", "a-token", None);
        let error = tokio::time::timeout(Duration::from_secs(3600), request)
            .await
            .expect("the time limit ends the request")
            .unwrap_err()
            .to_string();
        assert_eq!(error, "Network error: no answer within 30 seconds");
    }
}
