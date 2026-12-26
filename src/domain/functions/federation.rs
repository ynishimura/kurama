//! Pure functions for AWS federation
//!
//! This module contains pure functions for building federation URLs and credentials.
//! All functions are side-effect free - the actual HTTP calls are handled by ports.
//!
//! ## Architecture
//!
//! ```text
//! Credentials (domain type)
//!       │
//!       ▼ build_session_credentials()
//! SessionCredentials (JSON)
//!       │
//!       ▼ FederationService::console_url (HTTP)
//! SigninToken
//!       │
//!       ▼ build_console_url()
//! Console URL (String)
//! ```

use super::signing_target::is_region;
use crate::domain::constants::{DEFAULT_CONSOLE_URL, FEDERATION_ENDPOINT, FEDERATION_ISSUER};
use serde_json::{Value, json};

/// Build the AWS Console login URL
///
/// This is a pure function that constructs the federation URL from a signin token.
///
/// # Arguments
/// * `signin_token` - The signin token received from AWS federation endpoint
/// * `region` - The `region` of the profile, whose console home opens; without one, or with
///   a value that is no region and would name another host, the console chooses
///
/// # Returns
/// The complete federation URL for console login
///
/// # Example
/// ```ignore
/// let url = build_console_url("token123", Some("ap-northeast-1"));
/// assert!(url.contains("region%3Dap-northeast-1"));
/// ```
pub fn build_console_url(signin_token: &str, region: Option<&str>) -> String {
    let destination = match region.filter(|region| is_region(region)) {
        Some(region) => {
            format!("https://{region}.console.aws.amazon.com/console/home?region={region}")
        }
        None => DEFAULT_CONSOLE_URL.to_owned(),
    };

    let mut url = url::Url::parse(FEDERATION_ENDPOINT).expect("valid federation endpoint URL");
    url.query_pairs_mut().extend_pairs([
        ("Action", "login"),
        ("Issuer", FEDERATION_ISSUER),
        ("Destination", &destination),
        ("SigninToken", signin_token),
    ]);
    url.into()
}

/// Build session credentials JSON for federation
///
/// This is a pure function that converts AWS credentials into the JSON format
/// required by the federation endpoint.
///
/// # Arguments
/// * `access_key_id` - AWS access key ID
/// * `secret_access_key` - AWS secret access key
/// * `session_token` - AWS session token
///
/// # Returns
/// JSON value with the session credentials in federation format
///
/// # Example
/// ```ignore
/// let creds = build_session_credentials("AKIA...", "secret", "token");
/// assert_eq!(creds["sessionId"], "AKIA...");
/// ```
pub fn build_session_credentials(
    access_key_id: &str,
    secret_access_key: &str,
    session_token: &str,
) -> Value {
    json!({
        "sessionId": access_key_id,
        "sessionKey": secret_access_key,
        "sessionToken": session_token
    })
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    mod build_console_url_tests {
        use super::*;

        #[rstest::rstest]
        #[case("plain-token", None, "https://console.aws.amazon.com/")]
        #[case(
            "token+with/slashes==&part=value#fragment",
            Some("ap-northeast-1"),
            "https://ap-northeast-1.console.aws.amazon.com/console/home?region=ap-northeast-1"
        )]
        #[case("t", Some(""), "https://console.aws.amazon.com/")]
        #[case("t", Some("evil.example/x?"), "https://console.aws.amazon.com/")]
        #[case("t", Some("ap-northeast-1 # Tokyo"), "https://console.aws.amazon.com/")]
        fn opens_the_console_of_the_region(
            #[case] token: &str,
            #[case] region: Option<&str>,
            #[case] destination: &str,
        ) {
            let url = build_console_url(token, region);
            assert!(url.starts_with(FEDERATION_ENDPOINT), "{url}");
            let url = reqwest::Url::parse(&url).unwrap();
            let query: Vec<_> = url.query_pairs().collect();

            assert_eq!(
                query,
                vec![
                    ("Action".into(), "login".into()),
                    ("Issuer".into(), FEDERATION_ISSUER.into()),
                    ("Destination".into(), destination.into()),
                    ("SigninToken".into(), token.into()),
                ]
            );
            assert!(url.fragment().is_none());
        }
    }

    mod build_session_credentials_tests {
        use super::*;

        #[test]
        fn builds_correct_json_structure() {
            let creds = build_session_credentials("ACCESS_KEY", "SECRET_KEY", "SESSION_TOKEN");

            assert_eq!(creds["sessionId"], "ACCESS_KEY");
            assert_eq!(creds["sessionKey"], "SECRET_KEY");
            assert_eq!(creds["sessionToken"], "SESSION_TOKEN");
        }

        #[test]
        fn handles_special_characters() {
            let creds =
                build_session_credentials("AKIA+/TEST", "secret+/key=", "token+with/special=chars");

            assert_eq!(creds["sessionId"], "AKIA+/TEST");
            assert_eq!(creds["sessionKey"], "secret+/key=");
            assert_eq!(creds["sessionToken"], "token+with/special=chars");
        }
    }
}
