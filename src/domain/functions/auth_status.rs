//! What `kurama status` reports for an `[auth.*]` credential source: the
//! token in the store, whether the shell holds it, and whether getting a
//! token would need a person.

use crate::domain::types::Timestamp;

use super::oauth::TOKEN_REUSE_MARGIN;
use super::profile_status::{MACOS_ASKS, describe_remaining};
use crate::domain::types::{AuthKind, AuthSource, GrantType, NotKept, TokenBinding};

/// What the token store holds for one credential source, without the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenLookup {
    Stored {
        expires_at: Option<Timestamp>,
        refreshable: bool,
        /// The configuration the entry names as the one it was issued under.
        binding: Option<TokenBinding>,
    },
    /// One is stored, and macOS lets this build read it only after it asked
    /// the person, which nothing does before the token is used.
    StoredUnreadable,
    /// Why the store could not be read (for example a locked keychain).
    Unreadable(String),
    /// The store keeps nothing in this run.
    NotKept(NotKept),
}

/// Whether the key a person pastes for a source can be read, for a source
/// that names one (`keychain://`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastedKey {
    Kept,
    Missing,
    /// It is there, and macOS asks the person before this build reads it.
    StoredUnreadable,
    /// It is there and cannot be read: why, and what to do about it.
    Unreadable(String),
    /// Nothing keeps one in this run, which a login does not change: likewise.
    NoStore(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenState {
    /// A usable token is stored; `None` means it carries no expiration.
    Valid {
        expires_at: Option<Timestamp>,
    },
    /// The token a person pasted is there; when it ends is not known.
    Stored,
    /// The stored token is expired; `refreshable` when a refresh token exists.
    Expired {
        refreshable: bool,
    },
    Missing,
    /// A token is stored under the source's name, but another configuration
    /// got it: the section was edited since. No call uses it.
    OtherConfiguration,
    /// One is stored that this build may not read before macOS asked.
    StoredUnreadable,
    /// Why the store could not be read.
    Unreadable(String),
    /// No token is kept between runs, so a login would not change it.
    NotKept(NotKept),
    /// Nothing was looked up: a `kind = "token"` or `kind = "secrets"`
    /// source reads its values from 1Password or AWS, which `status` does not
    /// call.
    NotChecked,
}

impl TokenState {
    /// Stable identifier for JSON output.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Valid { .. } => "valid",
            Self::Stored => "stored",
            Self::Expired { .. } => "expired",
            // To a caller it is the same as no entry: there is no token to
            // use, and `status --ready` says why.
            Self::Missing | Self::OtherConfiguration => "missing",
            Self::StoredUnreadable => "stored_unreadable",
            Self::Unreadable(_) => "unreadable",
            Self::NotKept(_) => "not_kept",
            Self::NotChecked => "not_checked",
        }
    }
}

/// What differs between the kinds of source, one variant per kind, so a
/// row cannot claim a grant for a source that runs none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthDetail {
    /// The grant an OAuth source gets its first token from.
    OAuth { grant_type: GrantType },
    /// The header a `kind = "token"` source presents its credential in;
    /// `None` when it goes in a query parameter.
    Token { header: Option<String> },
    /// A `kind = "secrets"` source: its variables say all there is.
    Secrets,
}

impl AuthDetail {
    pub fn kind(&self) -> AuthKind {
        match self {
            Self::OAuth { .. } => AuthKind::OAuth,
            Self::Token { .. } => AuthKind::Token,
            Self::Secrets => AuthKind::Secrets,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthStatus {
    pub name: String,
    pub detail: AuthDetail,
    /// The variables `env` / `exec` set: one for a token, one per secret.
    pub env_vars: Vec<String>,
    pub token: TokenState,
    /// The pasted token, or the pasted client secret of an OAuth source.
    pub pasted: Option<PastedKey>,
    /// The shell holds this source's values (`KURAMA_AUTH`).
    pub active: bool,
    /// `kurama token` / `kurama api` would stop with exit code 3 without a
    /// terminal: no usable token, nothing to refresh, and the grant needs a
    /// person, or the key a person pastes is not at hand.
    pub needs_human: bool,
}

/// What `status` reports for one source. A `kind = "token"` or `kind =
/// "secrets"` source is reported without a lookup, but for a pasted key: its
/// values are in secret stores, and reading them would be the AWS or
/// 1Password call `status` promises not to make.
pub fn auth_status(
    source: &AuthSource,
    lookup: Option<&TokenLookup>,
    pasted: Option<PastedKey>,
    active_auth: Option<&str>,
    now: Timestamp,
) -> AuthStatus {
    let active = active_auth == Some(source.name());
    let env_vars = source.env_vars().into_iter().map(str::to_string).collect();
    let lacks_key = !matches!(pasted, None | Some(PastedKey::Kept));
    let not_checked = |detail| AuthStatus {
        name: source.name().to_string(),
        detail,
        env_vars,
        token: match &pasted {
            None => TokenState::NotChecked,
            Some(PastedKey::Kept) => TokenState::Stored,
            Some(PastedKey::Missing | PastedKey::NoStore(_)) => TokenState::Missing,
            Some(PastedKey::StoredUnreadable) => TokenState::StoredUnreadable,
            Some(PastedKey::Unreadable(why)) => TokenState::Unreadable(why.clone()),
        },
        pasted: pasted.clone(),
        active,
        needs_human: lacks_key,
    };
    let client = match source {
        AuthSource::Token(issued) => {
            return not_checked(AuthDetail::Token {
                header: issued.header_name().map(str::to_string),
            });
        }
        AuthSource::Secrets(_) => return not_checked(AuthDetail::Secrets),
        AuthSource::OAuth(client) => client,
    };
    let token = match lookup {
        None => TokenState::Missing,
        Some(TokenLookup::StoredUnreadable) => TokenState::StoredUnreadable,
        Some(TokenLookup::Unreadable(why)) => TokenState::Unreadable(why.clone()),
        Some(TokenLookup::NotKept(reason)) => TokenState::NotKept(*reason),
        Some(TokenLookup::Stored { binding, .. })
            if binding.as_ref() != Some(&client.binding()) =>
        {
            TokenState::OtherConfiguration
        }
        Some(TokenLookup::Stored {
            expires_at,
            refreshable,
            binding: _,
        }) => match expires_at {
            Some(expires_at) if *expires_at - now <= TOKEN_REUSE_MARGIN => TokenState::Expired {
                refreshable: *refreshable,
            },
            _ => TokenState::Valid {
                expires_at: *expires_at,
            },
        },
    };
    let needs_human = match token {
        TokenState::Valid { .. } => false,
        TokenState::Expired { refreshable: true } => lacks_key,
        _ => lacks_key || client.grant_type.needs_human(),
    };
    AuthStatus {
        name: client.name.clone(),
        detail: AuthDetail::OAuth {
            grant_type: client.grant_type,
        },
        env_vars: vec![client.env_var.clone()],
        active,
        needs_human,
        token,
        pasted,
    }
}

/// Short text for a session column: `valid (1h 52m)`, `valid`, `stored`,
/// `expired (refreshable)`, `expired`, `none`, `none (other configuration)`,
/// `stored, macOS asks`, `unreadable`, `not kept`, `not_checked`.
pub fn describe_token(state: &TokenState, now: Timestamp) -> String {
    match state {
        TokenState::Valid {
            expires_at: Some(expires_at),
        } => format!("valid ({})", describe_remaining(*expires_at, now)),
        TokenState::Valid { expires_at: None } => "valid".to_string(),
        TokenState::Stored => "stored".to_string(),
        TokenState::Expired { refreshable: true } => "expired (refreshable)".to_string(),
        TokenState::Expired { refreshable: false } => "expired".to_string(),
        TokenState::Missing => "none".to_string(),
        TokenState::OtherConfiguration => "none (other configuration)".to_string(),
        TokenState::StoredUnreadable => MACOS_ASKS.to_string(),
        TokenState::Unreadable(_) => "unreadable".to_string(),
        TokenState::NotKept(_) => "not kept".to_string(),
        TokenState::NotChecked => "not_checked".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::TimeDelta;
    use crate::domain::types::{
        DEFAULT_TOKEN_ENV_VAR, EndpointSource, OAuthClientConfig, OAuthEndpoints, SecretRef,
        TokenSourceConfig,
    };

    fn now() -> Timestamp {
        Timestamp::from_timestamp(1_800_000_000, 0).unwrap()
    }

    fn client(grant: GrantType) -> AuthSource {
        AuthSource::OAuth(OAuthClientConfig {
            name: "github".into(),
            grant_type: grant,
            endpoints: EndpointSource::Explicit(OAuthEndpoints {
                auth_url: Some("https://as/auth".into()),
                token_url: "https://as/token".into(),
                device_auth_url: Some("https://as/device".into()),
            }),
            client_id: "id".into(),
            client_secret: None,
            scopes: vec![],
            env_var: DEFAULT_TOKEN_ENV_VAR.into(),
            redirect_port: None,
        })
    }

    /// An entry that names no configuration.
    fn stored(expires_at: Option<Timestamp>, refreshable: bool) -> TokenLookup {
        TokenLookup::Stored {
            expires_at,
            refreshable,
            binding: None,
        }
    }

    /// `lookup` as `source` would have stored it.
    fn issued_under(lookup: TokenLookup, source: &AuthSource) -> TokenLookup {
        let AuthSource::OAuth(client) = source else {
            panic!("an OAuth source");
        };
        match lookup {
            TokenLookup::Stored {
                expires_at,
                refreshable,
                binding: _,
            } => TokenLookup::Stored {
                expires_at,
                refreshable,
                binding: Some(client.binding()),
            },
            TokenLookup::StoredUnreadable => TokenLookup::StoredUnreadable,
            TokenLookup::Unreadable(why) => TokenLookup::Unreadable(why),
            TokenLookup::NotKept(reason) => TokenLookup::NotKept(reason),
        }
    }

    fn issued() -> AuthSource {
        AuthSource::Token(TokenSourceConfig {
            name: "example".into(),
            token: SecretRef::parse("aws-secrets://dev/example/api-key").unwrap(),
            placement: crate::domain::types::TokenPlacement::Header {
                name: "X-API-Key".into(),
                format: "{token}".into(),
            },
            env_var: "EXAMPLE_TOKEN".into(),
        })
    }

    /// The credential of a `kind = "token"` source is in a secret store, so
    /// `status` reports it as unchecked and never as missing: "missing" is
    /// a state a person would try to fix with a login that does not exist.
    #[test]
    fn a_token_source_is_reported_without_a_lookup() {
        let status = auth_status(&issued(), None, None, Some("example"), now());
        assert_eq!(
            status.detail,
            AuthDetail::Token {
                header: Some("X-API-Key".into())
            }
        );
        assert_eq!(status.detail.kind(), AuthKind::Token);
        assert_eq!(status.env_vars, ["EXAMPLE_TOKEN"]);
        assert_eq!(status.token, TokenState::NotChecked);
        assert_eq!(status.token.as_str(), "not_checked");
        assert_eq!(describe_token(&status.token, now()), "not_checked");
        assert!(status.active);
        assert!(!status.needs_human);
    }

    /// A pasted key is looked up: a missing one is what `kurama login` mends.
    /// One that is there and cannot be read is no missing one.
    #[test]
    fn a_pasted_token_is_reported_as_what_the_store_has() {
        for (pasted, token, text, needs_human) in [
            (PastedKey::Kept, TokenState::Stored, "stored", false),
            (PastedKey::Missing, TokenState::Missing, "none", true),
            (
                PastedKey::NoStore("w".into()),
                TokenState::Missing,
                "none",
                true,
            ),
            (
                PastedKey::StoredUnreadable,
                TokenState::StoredUnreadable,
                "stored, macOS asks",
                true,
            ),
            (
                PastedKey::Unreadable("w".into()),
                TokenState::Unreadable("w".into()),
                "unreadable",
                true,
            ),
        ] {
            let status = auth_status(&issued(), None, Some(pasted.clone()), None, now());
            assert_eq!(status.token, token);
            assert_eq!(describe_token(&status.token, now()), text);
            assert_eq!(status.needs_human, needs_human);
            assert_eq!(status.pasted, Some(pasted));
        }
        assert_eq!(TokenState::Stored.as_str(), "stored");
    }

    /// A usable token needs no client secret; renewing or getting one does,
    /// whatever the grant.
    #[test]
    fn a_missing_client_secret_waits_for_a_person_when_a_token_is_needed() {
        let source = client(GrantType::ClientCredentials);
        let lasts =
            |hours| issued_under(stored(Some(now() + TimeDelta::hours(hours)), true), &source);
        for (lookup, needs_human) in [
            (Some(lasts(2)), false),
            (Some(lasts(-2)), true),
            (None, true),
        ] {
            let status = |pasted| auth_status(&source, lookup.as_ref(), Some(pasted), None, now());
            assert_eq!(status(PastedKey::Missing).needs_human, needs_human);
            assert!(!status(PastedKey::Kept).needs_human);
        }
    }

    /// A `kind = "secrets"` source is reported by its variable names, never
    /// a value, and like a token source without a lookup.
    #[test]
    fn a_secrets_source_is_reported_by_its_variables_without_a_lookup() {
        let source = AuthSource::Secrets(crate::domain::types::SecretsSourceConfig {
            name: "site".into(),
            env: [
                ("SITE_USER", "op://Agent/site/username"),
                ("SITE_OTP", "op://Agent/site/otp"),
            ]
            .into_iter()
            .map(|(var, reference)| (var.into(), SecretRef::parse(reference).unwrap()))
            .collect(),
        });
        let status = auth_status(&source, None, None, Some("site"), now());
        assert_eq!(status.detail, AuthDetail::Secrets);
        assert_eq!(status.detail.kind(), AuthKind::Secrets);
        assert_eq!(status.env_vars, ["SITE_OTP", "SITE_USER"]);
        assert_eq!(status.token, TokenState::NotChecked);
        assert!(status.active);
        assert!(!status.needs_human);
    }

    /// A stored token belongs to no `kind = "token"` source: were one ever
    /// passed in, reporting it would say a credential is cached that nothing
    /// wrote and `logout` cannot remove.
    #[test]
    fn a_token_source_ignores_a_lookup_it_was_handed() {
        let status = auth_status(
            &issued(),
            Some(&stored(Some(now() + TimeDelta::hours(2)), true)),
            None,
            None,
            now(),
        );
        assert_eq!(status.token, TokenState::NotChecked);
        assert!(!status.active);
    }

    /// A token usable for hours, with a refresh token besides, is no token
    /// of a source whose section was edited since: the row says what a call
    /// would find.
    #[test]
    fn a_token_issued_under_another_configuration_is_not_this_sources() {
        let fresh = stored(Some(now() + TimeDelta::hours(2)), true);
        let edited = issued_under(fresh.clone(), &client(GrantType::ClientCredentials));
        for (lookup, grant, needs_human) in [
            (edited.clone(), GrantType::AuthorizationCode, true),
            (fresh.clone(), GrantType::DeviceCode, true),
            (fresh, GrantType::ClientCredentials, false),
        ] {
            let status = auth_status(&client(grant), Some(&lookup), None, None, now());
            assert_eq!(status.token, TokenState::OtherConfiguration);
            assert_eq!(status.needs_human, needs_human);
        }
        // The documented values of `token` stay the ones a caller knows.
        assert_eq!(TokenState::OtherConfiguration.as_str(), "missing");
        assert_eq!(
            describe_token(&TokenState::OtherConfiguration, now()),
            "none (other configuration)"
        );
    }

    #[test]
    fn valid_token_needs_nobody_and_marks_the_active_source() {
        let status = auth_status(
            &client(GrantType::AuthorizationCode),
            Some(&issued_under(
                stored(Some(now() + TimeDelta::hours(2)), false),
                &client(GrantType::AuthorizationCode),
            )),
            None,
            Some("github"),
            now(),
        );
        assert_eq!(
            status.token,
            TokenState::Valid {
                expires_at: Some(now() + TimeDelta::hours(2))
            }
        );
        assert!(status.active);
        assert!(!status.needs_human);
        assert_eq!(status.env_vars, ["KURAMA_TOKEN"]);
        assert_eq!(
            status.detail,
            AuthDetail::OAuth {
                grant_type: GrantType::AuthorizationCode
            }
        );
    }

    #[rstest::rstest]
    #[case(None, GrantType::AuthorizationCode, TokenState::Missing, true)]
    #[case(None, GrantType::DeviceCode, TokenState::Missing, true)]
    #[case(None, GrantType::ClientCredentials, TokenState::Missing, false)]
    #[case(
        Some(TokenLookup::Unreadable("why".into())),
        GrantType::AuthorizationCode,
        TokenState::Unreadable("why".into()),
        true
    )]
    #[case(
        Some(TokenLookup::StoredUnreadable),
        GrantType::DeviceCode,
        TokenState::StoredUnreadable,
        true
    )]
    #[case(
        Some(TokenLookup::StoredUnreadable),
        GrantType::ClientCredentials,
        TokenState::StoredUnreadable,
        false
    )]
    #[case(
        Some(TokenLookup::NotKept(NotKept::NotOptedIn)),
        GrantType::DeviceCode,
        TokenState::NotKept(NotKept::NotOptedIn),
        true
    )]
    #[case(
        Some(TokenLookup::NotKept(NotKept::NotOptedIn)),
        GrantType::ClientCredentials,
        TokenState::NotKept(NotKept::NotOptedIn),
        false
    )]
    #[case(Some(stored(Some(now() - TimeDelta::hours(1)), true)), GrantType::AuthorizationCode, TokenState::Expired { refreshable: true }, false)]
    #[case(Some(stored(Some(now() + TimeDelta::seconds(30)), false)), GrantType::AuthorizationCode, TokenState::Expired { refreshable: false }, true)]
    #[case(Some(stored(None, false)), GrantType::AuthorizationCode, TokenState::Valid { expires_at: None }, false)]
    fn token_state_and_human_need(
        #[case] lookup: Option<TokenLookup>,
        #[case] grant: GrantType,
        #[case] expected: TokenState,
        #[case] needs_human: bool,
    ) {
        let lookup = lookup.map(|lookup| issued_under(lookup, &client(grant)));
        let status = auth_status(&client(grant), lookup.as_ref(), None, None, now());
        assert_eq!(status.token, expected);
        assert_eq!(status.needs_human, needs_human);
        assert!(!status.active);
    }

    #[rstest::rstest]
    #[case(TokenState::Valid { expires_at: Some(now() + TimeDelta::minutes(112)) }, "valid (1h 52m)")]
    #[case(TokenState::Valid { expires_at: None }, "valid")]
    #[case(TokenState::Expired { refreshable: true }, "expired (refreshable)")]
    #[case(TokenState::Expired { refreshable: false }, "expired")]
    #[case(TokenState::Missing, "none")]
    #[case(TokenState::StoredUnreadable, "stored, macOS asks")]
    #[case(TokenState::Unreadable("why".into()), "unreadable")]
    #[case(TokenState::NotKept(NotKept::NotOptedIn), "not kept")]
    fn token_descriptions(#[case] state: TokenState, #[case] expected: &str) {
        assert_eq!(describe_token(&state, now()), expected);
        assert!(!state.as_str().is_empty());
    }
}
