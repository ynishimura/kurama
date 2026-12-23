//! Bearer token issued by an OAuth 2.0 authorization server, as kept in the
//! token store, with the configuration it was issued under. Secrets are
//! zeroized on drop and redacted in `Debug`.

use crate::domain::types::Timestamp;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::GrantType;

/// The configuration a token was issued under: who issued it, to which
/// client, through which grant and for which scopes. The store keys an entry
/// by the source's name alone, and a name outlives what is written under
/// it, so an entry is used only by the configuration that got it. No part
/// of it is a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenBinding {
    /// The issuer, or the token endpoint when the URLs are written out.
    pub authority: String,
    pub client_id: String,
    pub grant_type: GrantType,
    /// Sorted and without repeats: the order scopes are written in is not a
    /// change of what was asked for.
    pub scopes: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct OAuthToken {
    pub access_token: String,
    #[serde(default = "default_token_type")]
    #[zeroize(skip)]
    pub token_type: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Absent when the server sent no `expires_in`: the token is used until
    /// the API rejects it.
    #[serde(default)]
    #[zeroize(skip)]
    pub expires_at: Option<Timestamp>,
    #[serde(default)]
    #[zeroize(skip)]
    pub scope: Option<String>,
    /// Absent in an entry an earlier kurama stored, which no configuration
    /// can claim.
    #[serde(default)]
    #[zeroize(skip)]
    pub binding: Option<TokenBinding>,
}

fn default_token_type() -> String {
    "Bearer".to_string()
}

impl OAuthToken {
    /// A minimal token, for tests and fixtures.
    pub fn bearer(access_token: impl Into<String>) -> Self {
        Self {
            access_token: access_token.into(),
            token_type: default_token_type(),
            refresh_token: None,
            expires_at: None,
            scope: None,
            binding: None,
        }
    }

    /// Whether the configuration `binding` describes is the one this token
    /// was issued under.
    pub fn is_issued_under(&self, binding: &TokenBinding) -> bool {
        self.binding.as_ref() == Some(binding)
    }

    /// When nothing of it is of use any more. A refresh token outlives
    /// `expires_at`, and its own end is not known.
    pub fn ends_at(&self) -> Option<Timestamp> {
        match self.refresh_token {
            Some(_) => None,
            None => self.expires_at,
        }
    }

    /// The `Authorization` header value.
    pub fn authorization_header(&self) -> String {
        let scheme = if self.token_type.eq_ignore_ascii_case("bearer") {
            "Bearer"
        } else {
            self.token_type.as_str()
        };
        format!("{scheme} {}", self.access_token)
    }
}

impl std::fmt::Debug for OAuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthToken")
            .field("access_token", &"[REDACTED]")
            .field("token_type", &self.token_type)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .field("binding", &self.binding)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_token_reads_the_previous_releases_fractional_expiration() {
        let old = r#"{"access_token":"example","token_type":"Bearer","refresh_token":null,"expires_at":"2030-01-01T12:00:00.123400Z","scope":null,"binding":null}"#;
        let token: OAuthToken = serde_json::from_str(old).unwrap();
        assert_eq!(
            token.expires_at,
            Timestamp::from_timestamp(1_893_499_200, 123_400_000)
        );
        assert_eq!(serde_json::to_string(&token).unwrap(), old);
    }

    /// A store that drops a token with its access token would ask for a new
    /// sign-in every hour.
    #[test]
    fn a_token_with_a_refresh_token_has_no_known_end() {
        let mut token = OAuthToken::bearer("a");
        assert_eq!(token.ends_at(), None);
        token.expires_at = Timestamp::from_timestamp(1_893_499_200, 0);
        assert_eq!(token.ends_at(), token.expires_at);
        token.refresh_token = Some("r".into());
        assert_eq!(token.ends_at(), None);
    }

    #[test]
    fn debug_redacts_both_tokens() {
        let mut token = OAuthToken::bearer("access-secret");
        token.refresh_token = Some("refresh-secret".into());
        let debug = format!("{token:?}");
        assert!(!debug.contains("access-secret"));
        assert!(!debug.contains("refresh-secret"));
        assert!(debug.contains("Bearer"));
    }

    #[test]
    fn stored_json_without_optional_fields_reads_back() {
        let token: OAuthToken = serde_json::from_str(r#"{"access_token":"abc"}"#).unwrap();
        assert_eq!(token.token_type, "Bearer");
        assert!(token.refresh_token.is_none());
        assert!(token.expires_at.is_none());
        assert_eq!(token.authorization_header(), "Bearer abc");
    }

    #[test]
    fn an_entry_of_an_earlier_kurama_is_issued_under_no_configuration() {
        let binding = TokenBinding {
            authority: "https://as.example.com/token".into(),
            client_id: "client-1".into(),
            grant_type: GrantType::ClientCredentials,
            scopes: vec!["read".into()],
        };
        let mut token: OAuthToken = serde_json::from_str(r#"{"access_token":"abc"}"#).unwrap();
        assert_eq!(token.binding, None);
        assert!(!token.is_issued_under(&binding));
        token.binding = Some(binding.clone());
        let stored = serde_json::to_string(&token).unwrap();
        let read: OAuthToken = serde_json::from_str(&stored).unwrap();
        assert!(read.is_issued_under(&binding));
        let other = TokenBinding {
            client_id: "client-2".into(),
            ..binding
        };
        assert!(!read.is_issued_under(&other));
    }

    #[test]
    fn lowercase_bearer_is_normalized_and_other_schemes_are_kept() {
        let mut token = OAuthToken::bearer("abc");
        token.token_type = "bearer".into();
        assert_eq!(token.authorization_header(), "Bearer abc");
        token.token_type = "MAC".into();
        assert_eq!(token.authorization_header(), "MAC abc");
    }
}
