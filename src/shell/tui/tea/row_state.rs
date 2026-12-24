//! The STATE column of the home screen, in plain words: whether Enter can use
//! the row as it is, or what it needs first, and nothing where kurama does not
//! know. What `kurama status` calls the session or the token is in the
//! details. Pure.

use crate::domain::functions::auth_status::{AuthStatus, TokenState};
use crate::domain::functions::profile_status::{ProfileStatus, describe_remaining};
use crate::domain::types::{SigningKeys, Timestamp};

const READY: &str = "ready";
const NEEDS_LOGIN: &str = "needs login";

pub fn state_of_profile(status: &ProfileStatus, now: Timestamp) -> String {
    let needed = match &status.keys {
        SigningKeys::Missing(_) => Some("needs access keys"),
        SigningKeys::Unusable(_) => Some("needs fixing"),
        SigningKeys::Sso { .. } if status.lack().is_some() => Some(NEEDS_LOGIN),
        SigningKeys::Sso { .. } | SigningKeys::Sdk | SigningKeys::OnePassword => {
            status.needs_code.then_some("needs an MFA code")
        }
    };
    needed.map_or_else(
        || ready_until(status.session.expires_at(), now),
        str::to_owned,
    )
}

/// Of a source, and of the API that signs in with it.
pub fn state_of_source(status: &AuthStatus, now: Timestamp) -> String {
    match status.token {
        TokenState::Valid { expires_at } => ready_until(expires_at, now),
        TokenState::Expired { refreshable: true } => READY.to_owned(),
        // A run gets it, or reads it, on its own.
        _ if !status.needs_human => String::new(),
        TokenState::NotKept(_) => "login not kept".to_owned(),
        TokenState::Expired { refreshable: false }
        | TokenState::Missing
        | TokenState::OtherConfiguration
        | TokenState::Unreadable
        | TokenState::NotChecked => NEEDS_LOGIN.to_owned(),
    }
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
    use crate::domain::functions::auth_status::AuthDetail;
    use crate::domain::functions::profile_status::SessionState;
    use crate::domain::types::{GrantType, NotKept, SsoLogin, TimeDelta};
    use crate::shell::tui::testing::fixtures::{now, profile};

    #[test]
    fn a_profile_is_ready_or_says_what_it_needs() {
        let expires_at = now() + TimeDelta::minutes(719);
        let sso = |login| SigningKeys::Sso {
            profile: "corp".into(),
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
        use SessionState::{CacheDisabled, Missing, NotRequired, Sso, Unusable, Valid};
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
            // First the keys, then the code.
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
            (TokenState::Expired { refreshable: true }, false, "ready"),
            (
                TokenState::Expired { refreshable: false },
                true,
                "needs login",
            ),
            (TokenState::Missing, true, "needs login"),
            (TokenState::OtherConfiguration, true, "needs login"),
            (TokenState::Unreadable, true, "needs login"),
            (TokenState::NotKept(not_kept), true, "login not kept"),
            (TokenState::Missing, false, ""),
            (TokenState::NotKept(not_kept), false, ""),
            (TokenState::NotChecked, false, ""),
        ] {
            assert_eq!(state(token.clone(), needs_human), expected, "{token:?}");
        }
    }
}
