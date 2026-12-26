//! The STATE column of the home screen, in plain words: whether Enter can use
//! the row as it is, or what it needs first, and nothing where kurama does not
//! know. What `kurama status` calls the session or the token is in the
//! details. Pure.

use crate::domain::functions::auth_status::{AuthStatus, PastedKey, TokenState};
use crate::domain::functions::profile_status::{
    MACOS_ASKS, ProfileStatus, SessionState, describe_remaining,
};
use crate::domain::types::{SigningKeys, Timestamp};

const READY: &str = "ready";
const NEEDS_LOGIN: &str = "needs login";

pub fn state_of_profile(status: &ProfileStatus, now: Timestamp) -> String {
    let needed = match &status.keys {
        SigningKeys::Missing(_) => Some("needs access keys"),
        SigningKeys::Unusable(_) => Some("needs fixing"),
        SigningKeys::Sso { .. } if status.lack().is_some() => Some(NEEDS_LOGIN),
        SigningKeys::Sso { .. } | SigningKeys::Sdk | SigningKeys::OnePassword => {
            match status.session {
                SessionState::StoredUnreadable => Some(MACOS_ASKS),
                _ => status.needs_code.then_some("needs an MFA code"),
            }
        }
    };
    needed.map_or_else(
        || ready_until(status.session.expires_at(), now),
        str::to_owned,
    )
}

/// Of a source, and of the API that signs in with it.
pub fn state_of_source(status: &AuthStatus, now: Timestamp) -> String {
    let state = match (&status.token, &status.pasted) {
        (TokenState::Valid { expires_at }, _) => return ready_until(*expires_at, now),
        (_, Some(PastedKey::Missing)) => "needs a key",
        (_, Some(PastedKey::Unreadable(_))) => "key unreadable",
        (_, Some(PastedKey::NoStore(_))) => "key not kept",
        (TokenState::StoredUnreadable, _) | (_, Some(PastedKey::StoredUnreadable)) => MACOS_ASKS,
        (TokenState::Stored | TokenState::Expired { refreshable: true }, _) => READY,
        // A run gets it, or reads it, on its own.
        _ if !status.needs_human => "",
        (TokenState::NotKept(_), _) => "login not kept",
        (
            TokenState::Expired { refreshable: false }
            | TokenState::Missing
            | TokenState::OtherConfiguration
            | TokenState::Unreadable(_)
            | TokenState::NotChecked,
            _,
        ) => NEEDS_LOGIN,
    };
    state.to_owned()
}

fn ready_until(end: Option<Timestamp>, now: Timestamp) -> String {
    match end {
        Some(end) => format!("{READY} ({})", describe_remaining(end, now)),
        None => READY.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::config::Config;
    use crate::domain::functions::auth_status::{AuthDetail, auth_status};
    use crate::domain::types::{AuthSource, GrantType, NotKept, SsoLogin, TimeDelta};
    use crate::shell::tui::testing::fixtures::{now, profile};

    #[test]
    fn a_profile_is_ready_or_says_what_it_needs() {
        let expires_at = now() + TimeDelta::minutes(719);
        let sso = |login| SigningKeys::Sso {
            profile: "corp".into(),
            account_id: String::new(),
            role_name: String::new(),
            portal: Default::default(),
            login,
        };
        let state = |session, keys, needs_code| {
            let status = ProfileStatus {
                keys,
                needs_code,
                ..profile("dev", session)
            };
            state_of_profile(&status, now())
        };
        use SessionState::{
            CacheDisabled, Missing, NotRequired, Sso, StoredUnreadable, Unusable, Valid,
        };
        for (session, keys, needs_code, expected) in [
            (NotRequired, SigningKeys::Sdk, false, "ready"),
            (
                Valid { expires_at },
                SigningKeys::Sdk,
                false,
                "ready (11h 59m)",
            ),
            // 1Password has the code, or only a person.
            (Missing, SigningKeys::OnePassword, false, "ready"),
            (Missing, SigningKeys::Sdk, true, "needs an MFA code"),
            (CacheDisabled, SigningKeys::Sdk, true, "needs an MFA code"),
            // Whoever has the code, the session may do without it.
            (
                StoredUnreadable,
                SigningKeys::Sdk,
                true,
                "stored, macOS asks",
            ),
            (
                StoredUnreadable,
                SigningKeys::OnePassword,
                false,
                "stored, macOS asks",
            ),
            // First the keys, then the code.
            (
                StoredUnreadable,
                SigningKeys::Missing("dev".into()),
                true,
                "needs access keys",
            ),
            (
                Missing,
                SigningKeys::Missing("dev".into()),
                true,
                "needs access keys",
            ),
            (
                Unusable,
                SigningKeys::Unusable("why".into()),
                true,
                "needs fixing",
            ),
        ] {
            assert_eq!(state(session, keys, needs_code), expected);
        }
        for (login, expected) in [
            (SsoLogin::Valid { expires_at }, "ready (11h 59m)"),
            (SsoLogin::Expired { renewable: true }, "ready"),
            (SsoLogin::Expired { renewable: false }, "needs login"),
            (SsoLogin::Missing, "needs login"),
        ] {
            assert_eq!(state(Sso(login), sso(login), false), expected);
        }
    }

    #[test]
    fn a_source_says_nothing_of_what_a_run_gets_on_its_own() {
        let state = |token, needs_human| {
            let status = AuthStatus {
                pasted: None,
                name: "github".into(),
                detail: AuthDetail::OAuth {
                    grant_type: GrantType::AuthorizationCode,
                },
                env_vars: Vec::new(),
                token,
                active: false,
                needs_human,
            };
            state_of_source(&status, now())
        };
        let expires_at = Some(now() + TimeDelta::minutes(59));
        let not_kept = NotKept::OutOfReach("SSH_CONNECTION is set");
        for (token, needs_human, expected) in [
            (TokenState::Valid { expires_at }, false, "ready (59m)"),
            (TokenState::Valid { expires_at: None }, false, "ready"),
            (TokenState::Stored, false, "ready"),
            (TokenState::Expired { refreshable: true }, false, "ready"),
            (
                TokenState::Expired { refreshable: false },
                true,
                "needs login",
            ),
            (TokenState::Missing, true, "needs login"),
            (TokenState::OtherConfiguration, true, "needs login"),
            (TokenState::Unreadable("why".into()), true, "needs login"),
            (TokenState::StoredUnreadable, true, "stored, macOS asks"),
            (TokenState::StoredUnreadable, false, "stored, macOS asks"),
            (TokenState::NotKept(not_kept), true, "login not kept"),
            (TokenState::Missing, false, ""),
            (TokenState::NotKept(not_kept), false, ""),
            (TokenState::NotChecked, false, ""),
        ] {
            assert_eq!(state(token.clone(), needs_human), expected, "{token:?}");
        }
    }

    /// Of a token, and of the client secret that every login needs.
    #[test]
    fn a_source_says_what_its_pasted_key_lacks() {
        const CONFIG: &str = "[auth.a]\nkind = 'token'\ntoken = 'keychain://a'\n\
            [auth.b]\nkind = 'oauth'\ngrant_type = 'client_credentials'\nclient_id = 'k'\n\
            token_url = 'https://b.example/t'\nclient_secret = 'keychain://b'\n";
        let sources = Config::parse(CONFIG).unwrap().auth_sources();
        let state = |source: &AuthSource, pasted: PastedKey| {
            state_of_source(&auth_status(source, None, Some(pasted), None, now()), now())
        };
        for (pasted, expected) in [
            (PastedKey::Missing, "needs a key"),
            (PastedKey::Unreadable("why".into()), "key unreadable"),
            (PastedKey::NoStore("why".into()), "key not kept"),
            (PastedKey::StoredUnreadable, "stored, macOS asks"),
        ] {
            for source in &sources {
                assert_eq!(state(source, pasted.clone()), expected, "{}", source.name());
            }
        }
        assert_eq!(state(&sources[0], PastedKey::Kept), "ready");
        // A run gets the token with it.
        assert_eq!(state(&sources[1], PastedKey::Kept), "");
    }
}
