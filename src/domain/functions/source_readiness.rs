//! Whether each configured source can be used right now without a person, from what `status` already read; no I/O.
use crate::domain::functions::auth_status::{AuthStatus, TokenState};
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::profile_status::{ProfileStatus, SessionState, describe_remaining};
use crate::domain::types::Timestamp;
use crate::domain::types::{AuthSource, ProfileAuth, SecretRef};
use serde::Serialize;

/// Whether a call through a source would go through now. Ordered from the
/// best to the worst: a source that depends on others is as ready as the
/// least ready of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    /// A call goes through without anyone.
    Ready,
    /// A call goes through, but 1Password asks a person to approve a read
    /// first; without one it fails once `[onepassword] timeout` passes.
    WillPrompt,
    /// Only a person can go on: a call without a terminal stops with exit
    /// code 3 until one runs `next_actions`. On a terminal kurama asks for an
    /// MFA code itself.
    NeedsHuman,
    /// The configuration names what does not exist; no call can work.
    Misconfigured,
}

/// One row of `kurama status --ready`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceReadiness {
    pub name: String,
    /// `aws`, `auth`, `api` or `db`, as `status` names them.
    pub kind: &'static str,
    pub state: Readiness,
    pub reason: String,
    /// When the session or token the state rests on ends.
    pub expires_at: Option<String>,
    /// Commands a person runs to make the source ready.
    pub next_actions: Vec<String>,
}

/// Whether 1Password can be read without a person: a service account token
/// in the environment, or a keychain entry the configuration names.
#[derive(Clone, Copy, Debug)]
pub struct OnePassword {
    pub headless: bool,
}

/// What a source rests on, as a state, a reason and what to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub state: Readiness,
    pub reason: String,
    pub next_actions: Vec<String>,
}

impl Condition {
    fn ready(reason: impl Into<String>) -> Self {
        Self {
            state: Readiness::Ready,
            reason: reason.into(),
            next_actions: vec![],
        }
    }

    fn of(row: &SourceReadiness) -> Self {
        Self {
            state: row.state,
            reason: format!("through {} {}: {}", row.kind, row.name, row.reason),
            next_actions: row.next_actions.clone(),
        }
    }

    /// The least ready of `self` and `other`; its reason explains the state,
    /// and every action either needs is kept once.
    fn and(self, other: Self) -> Self {
        let (mut worst, best) = if other.state > self.state {
            (other, self)
        } else {
            (self, other)
        };
        for action in best.next_actions {
            if !worst.next_actions.contains(&action) {
                worst.next_actions.push(action);
            }
        }
        worst
    }

    pub fn row(
        self,
        name: &str,
        kind: &'static str,
        expires_at: Option<String>,
    ) -> SourceReadiness {
        SourceReadiness {
            name: name.to_owned(),
            kind,
            state: self.state,
            reason: self.reason,
            expires_at,
            next_actions: self.next_actions,
        }
    }
}

fn login(name: &str) -> Vec<String> {
    vec![format!("kurama login {}", shell_quote(name))]
}

/// `kurama login` keeps the MFA session for the runs after it. With no cache
/// to keep it in it refuses, and `kurama env` gives a shell the credentials.
fn authenticate(status: &ProfileStatus) -> Vec<String> {
    match status.session {
        SessionState::CacheDisabled => vec![format!("kurama env {}", shell_quote(&status.name))],
        _ => login(&status.name),
    }
}

pub fn aws_readiness(
    status: &ProfileStatus,
    one_password: OnePassword,
    now: Timestamp,
) -> SourceReadiness {
    let name = &status.name;
    let why = match status.session {
        SessionState::Unreadable => "the cached MFA session cannot be read",
        SessionState::CacheDisabled => "the MFA session cache is disabled",
        _ => "no MFA session is cached",
    };
    let (condition, expires_at) = match &status.session {
        SessionState::NotRequired => (
            Condition::ready(match status.auth() {
                ProfileAuth::Role => "no MFA: the role is assumed as is",
                ProfileAuth::IamUser => {
                    "no MFA: the IAM user's long-term keys are used as they are"
                }
            }),
            None,
        ),
        SessionState::Valid { expires_at } => (
            Condition::ready(format!(
                "MFA session valid for {}",
                describe_remaining(*expires_at, now)
            )),
            Some(expires_at.utc_seconds()),
        ),
        _ if status.needs_human => (
            Condition {
                state: Readiness::NeedsHuman,
                reason: format!("MFA is required, {why} and only a person has the code"),
                next_actions: authenticate(status),
            },
            None,
        ),
        _ if one_password.headless => (
            Condition::ready(format!(
                "{why}; the TOTP comes from 1Password with the service account"
            )),
            None,
        ),
        _ => (
            Condition {
                state: Readiness::WillPrompt,
                reason: format!("{why}; reading the TOTP from 1Password asks a person to approve"),
                next_actions: authenticate(status),
            },
            None,
        ),
    };
    condition.row(name, "aws", expires_at)
}

/// Where the keys are that sign for an AWS profile, from the settings alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningKeys<'a> {
    /// Where the AWS SDK gets them without a person.
    Sdk,
    /// In a 1Password item.
    OnePassword,
    /// Nowhere: neither an AWS file nor 1Password has keys for this profile.
    Missing(&'a str),
}

/// The row of an AWS profile, which says what MFA takes, held to the `keys`
/// that sign for it too. A cached MFA session signs in their place.
pub fn require_keys(
    row: SourceReadiness,
    session: &SessionState,
    keys: SigningKeys,
    one_password: OnePassword,
) -> SourceReadiness {
    let keys = match keys {
        _ if matches!(session, SessionState::Valid { .. }) => return row,
        SigningKeys::Sdk => return row,
        SigningKeys::OnePassword if one_password.headless => return row,
        SigningKeys::OnePassword => Condition {
            state: Readiness::WillPrompt,
            reason: "reading the keys from 1Password asks a person to approve".into(),
            next_actions: vec![],
        },
        SigningKeys::Missing(profile) => Condition {
            state: Readiness::NeedsHuman,
            reason: format!("neither the AWS files nor 1Password has keys for {profile}"),
            next_actions: vec![match profile {
                "default" => "aws configure".into(),
                _ => format!("aws configure --profile {}", shell_quote(profile)),
            }],
        },
    };
    let mfa = Condition {
        state: row.state,
        reason: row.reason,
        next_actions: row.next_actions,
    };
    keys.and(mfa).row(&row.name, row.kind, row.expires_at)
}

/// What reading a configured secret takes: nothing for a literal, 1Password
/// for `op://`, the role of an AWS profile for `aws-*://`.
pub fn secret_condition(
    secret: &SecretRef,
    one_password: OnePassword,
    aws: &dyn Fn(&str) -> Condition,
) -> Condition {
    match secret {
        SecretRef::Literal(_) => Condition::ready("the secret is written in the configuration"),
        SecretRef::OnePassword(_) if one_password.headless => {
            Condition::ready("the secret is read from 1Password with the service account")
        }
        SecretRef::OnePassword(_) => Condition {
            state: Readiness::WillPrompt,
            reason: "reading the secret from 1Password asks a person to approve".into(),
            next_actions: vec![],
        },
        SecretRef::Aws(reference) => aws(&reference.aws_profile),
    }
}

pub fn auth_readiness(
    source: &AuthSource,
    status: &AuthStatus,
    one_password: OnePassword,
    aws: &dyn Fn(&str) -> Condition,
    now: Timestamp,
) -> SourceReadiness {
    let name = source.name();
    let client = match source {
        AuthSource::Token(issued) => {
            return Condition::ready("the credential is read from its reference on each call")
                .and(secret_condition(&issued.token, one_password, aws))
                .row(name, "auth", None);
        }
        AuthSource::Secrets(secrets) => {
            return secrets
                .env
                .values()
                .fold(
                    Condition::ready("the secrets are read from their references on each exec"),
                    |condition, reference| {
                        condition.and(secret_condition(reference, one_password, aws))
                    },
                )
                .row(name, "auth", None);
        }
        AuthSource::OAuth(client) => client,
    };
    let secret = || match &client.client_secret {
        Some(secret) => secret_condition(secret, one_password, aws),
        None => Condition::ready("the client has no secret"),
    };
    let (condition, expires_at) = match &status.token {
        TokenState::Valid { expires_at } => (
            Condition::ready(match expires_at {
                Some(at) => format!("token valid for {}", describe_remaining(*at, now)),
                None => "token valid, with no expiration".into(),
            }),
            expires_at.map(Timestamp::utc_seconds),
        ),
        TokenState::Expired { refreshable: true } => (
            Condition::ready("token expired; the refresh token renews it on the next call")
                .and(secret()),
            None,
        ),
        token => {
            let why = match token {
                TokenState::Expired { .. } => "the token expired and there is no refresh token",
                TokenState::Unreadable => "the stored token cannot be read",
                TokenState::OtherConfiguration => {
                    "the stored token was not issued under the current configuration"
                }
                _ => "no token is stored",
            };
            let condition = if client.grant_type.needs_human() {
                Condition {
                    state: Readiness::NeedsHuman,
                    reason: format!(
                        "{why}; the {} grant needs a person to log in",
                        client.grant_type.as_str()
                    ),
                    next_actions: login(name),
                }
            } else {
                Condition::ready(format!(
                    "{why}; the {} grant gets one without a person",
                    client.grant_type.as_str()
                ))
                .and(secret())
            };
            (condition, None)
        }
    };
    condition.row(name, "auth", expires_at)
}

/// A source that runs through others (`[api.*]`, `[db.*]`): as ready as the
/// least ready of what it needs, or ready with `alone` when it needs nothing.
pub fn dependent_readiness(
    name: &str,
    kind: &'static str,
    needs: Vec<Condition>,
    alone: &str,
) -> SourceReadiness {
    needs
        .into_iter()
        .reduce(Condition::and)
        .unwrap_or_else(|| Condition::ready(alone))
        .row(name, kind, None)
}

/// The condition of a source another one names: its row, or misconfigured
/// when the configuration names what there is not.
pub fn named(rows: &[SourceReadiness], kind: &'static str, name: &str) -> Condition {
    match rows.iter().find(|row| row.kind == kind && row.name == name) {
        Some(row) => Condition::of(row),
        None => Condition {
            state: Readiness::Misconfigured,
            reason: format!("names the {kind} {name}, which is not configured"),
            next_actions: vec!["kurama config check".into()],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{GrantType, OAuthClientConfig};

    fn now() -> Timestamp {
        crate::domain::types::Timestamp::parse_rfc3339("2030-01-01T00:00:00Z").unwrap()
    }

    fn profile(session: SessionState) -> ProfileStatus {
        ProfileStatus {
            name: "ops".into(),
            role_arn: None,
            region: None,
            mfa_serial: Some("arn:mfa".into()),
            active: false,
            session,
            needs_human: false,
        }
    }

    const HEADLESS: OnePassword = OnePassword { headless: true };
    const PROMPTING: OnePassword = OnePassword { headless: false };

    /// An agent hands the command to a person, who runs it as it is.
    #[test]
    fn a_next_action_quotes_a_name_that_holds_a_space() {
        for (session, command) in [
            (SessionState::Missing, "kurama login 'dev team'"),
            (SessionState::CacheDisabled, "kurama env 'dev team'"),
        ] {
            let status = ProfileStatus {
                name: "dev team".into(),
                needs_human: true,
                ..profile(session)
            };
            let readiness = aws_readiness(&status, PROMPTING, now());
            assert_eq!(readiness.next_actions, [command]);
        }
    }

    /// Without MFA, the reason says what is handed out: a role session, or
    /// the IAM user's own keys when the profile has no `role_arn`.
    #[test]
    fn source_readiness_without_mfa_names_the_role_or_the_iam_user() {
        let user = ProfileStatus {
            mfa_serial: None,
            ..profile(SessionState::NotRequired)
        };
        let ready = aws_readiness(&user, PROMPTING, now());
        assert_eq!(ready.state, Readiness::Ready);
        assert_eq!(
            ready.reason,
            "no MFA: the IAM user's long-term keys are used as they are"
        );
        let role = ProfileStatus {
            role_arn: Some("arn:aws:iam::123456789012:role/Ops".into()),
            ..user
        };
        assert_eq!(
            aws_readiness(&role, PROMPTING, now()).reason,
            "no MFA: the role is assumed as is"
        );
    }

    #[test]
    fn source_readiness_of_a_profile_follows_its_mfa_session() {
        let valid = aws_readiness(
            &profile(SessionState::Valid {
                expires_at: now() + crate::domain::types::TimeDelta::minutes(90),
            }),
            PROMPTING,
            now(),
        );
        assert_eq!(valid.state, Readiness::Ready);
        assert_eq!(valid.reason, "MFA session valid for 1h 30m");
        assert_eq!(valid.expires_at.as_deref(), Some("2030-01-01T01:30:00Z"));
        let login = &["kurama login ops"][..];
        let env = &["kurama env ops"][..];
        for (session, needs_human, one_password, state, actions) in [
            (
                SessionState::Missing,
                true,
                HEADLESS,
                Readiness::NeedsHuman,
                login,
            ),
            (
                SessionState::Missing,
                false,
                PROMPTING,
                Readiness::WillPrompt,
                login,
            ),
            (
                SessionState::Missing,
                false,
                HEADLESS,
                Readiness::Ready,
                &[],
            ),
            (
                SessionState::CacheDisabled,
                true,
                PROMPTING,
                Readiness::NeedsHuman,
                env,
            ),
            (
                SessionState::CacheDisabled,
                false,
                PROMPTING,
                Readiness::WillPrompt,
                env,
            ),
        ] {
            let status = ProfileStatus {
                needs_human,
                ..profile(session)
            };
            let row = aws_readiness(&status, one_password, now());
            assert_eq!(row.state, state, "{row:?}");
            assert_eq!(row.next_actions, actions);
        }
        let without_mfa = aws_readiness(&profile(SessionState::NotRequired), PROMPTING, now());
        assert_eq!(without_mfa.state, Readiness::Ready);
    }

    /// A row says what MFA takes; the keys that sign can only make it worse,
    /// and count for nothing while a session signs in their place.
    #[test]
    fn require_keys_holds_a_profile_to_the_keys_that_sign_for_it() {
        let held = |session: SessionState, keys, one_password| {
            let row = aws_readiness(&profile(session.clone()), one_password, now());
            let held = require_keys(row, &session, keys, one_password);
            (held.state, held.next_actions)
        };
        let missing = SigningKeys::Missing("a b");
        let configure = "aws configure --profile 'a b'".to_owned();
        let valid = SessionState::Valid {
            expires_at: now() + crate::domain::types::TimeDelta::minutes(90),
        };
        let no_mfa = SessionState::NotRequired;
        for (session, keys, one_password, state, actions) in [
            (
                &no_mfa,
                SigningKeys::Sdk,
                PROMPTING,
                Readiness::Ready,
                vec![],
            ),
            (
                &no_mfa,
                SigningKeys::OnePassword,
                HEADLESS,
                Readiness::Ready,
                vec![],
            ),
            (
                &no_mfa,
                SigningKeys::OnePassword,
                PROMPTING,
                Readiness::WillPrompt,
                vec![],
            ),
            (
                &no_mfa,
                SigningKeys::Missing("default"),
                HEADLESS,
                Readiness::NeedsHuman,
                vec!["aws configure".to_owned()],
            ),
            (
                &SessionState::Missing,
                missing,
                PROMPTING,
                Readiness::NeedsHuman,
                vec![configure, "kurama login ops".to_owned()],
            ),
            (&valid, missing, PROMPTING, Readiness::Ready, vec![]),
        ] {
            assert_eq!(
                held(session.clone(), keys, one_password),
                (state, actions),
                "{session:?} {keys:?}"
            );
        }
    }

    fn oauth(grant_type: GrantType, secret: Option<SecretRef>) -> AuthSource {
        AuthSource::OAuth(OAuthClientConfig {
            name: "gh".into(),
            grant_type,
            endpoints: crate::domain::types::EndpointSource::Issuer("https://id".into()),
            client_id: "id".into(),
            client_secret: secret,
            scopes: vec![],
            env_var: "GH".into(),
            redirect_port: None,
        })
    }

    fn status(token: TokenState) -> AuthStatus {
        AuthStatus {
            name: "gh".into(),
            detail: super::super::auth_status::AuthDetail::OAuth {
                grant_type: GrantType::AuthorizationCode,
            },
            env_vars: vec!["GH".into()],
            token,
            active: false,
            needs_human: false,
        }
    }

    fn no_aws(_: &str) -> Condition {
        unreachable!("no AWS reference here")
    }

    #[test]
    fn source_readiness_of_an_oauth_source_names_the_login_it_waits_for() {
        let code = oauth(GrantType::AuthorizationCode, None);
        for token in [
            TokenState::Missing,
            TokenState::Expired { refreshable: false },
            TokenState::Unreadable,
        ] {
            let row = auth_readiness(&code, &status(token), HEADLESS, &no_aws, now());
            assert_eq!(row.state, Readiness::NeedsHuman);
            assert_eq!(row.next_actions, ["kurama login gh"]);
            assert!(row.reason.contains("authorization_code"), "{}", row.reason);
        }
        let edited = auth_readiness(
            &code,
            &status(TokenState::OtherConfiguration),
            HEADLESS,
            &no_aws,
            now(),
        );
        assert_eq!(edited.state, Readiness::NeedsHuman);
        assert_eq!(edited.next_actions, ["kurama login gh"]);
        assert_eq!(
            edited.reason,
            "the stored token was not issued under the current configuration; \
             the authorization_code grant needs a person to log in"
        );
        let refreshable = auth_readiness(
            &code,
            &status(TokenState::Expired { refreshable: true }),
            HEADLESS,
            &no_aws,
            now(),
        );
        assert_eq!(refreshable.state, Readiness::Ready);
        let machine = oauth(
            GrantType::ClientCredentials,
            Some(SecretRef::OnePassword("op://v/i/f".into())),
        );
        let prompting = auth_readiness(
            &machine,
            &status(TokenState::Missing),
            PROMPTING,
            &no_aws,
            now(),
        );
        assert_eq!(prompting.state, Readiness::WillPrompt);
        assert!(!prompting.reason.contains("op://"), "{}", prompting.reason);
        let headless = auth_readiness(
            &machine,
            &status(TokenState::Missing),
            HEADLESS,
            &no_aws,
            now(),
        );
        assert_eq!(headless.state, Readiness::Ready);
    }

    #[test]
    fn source_readiness_of_a_secret_follows_its_reference_and_never_names_it() {
        let op = SecretRef::OnePassword("op://Agent/item/field".into());
        assert_eq!(
            secret_condition(&op, PROMPTING, &no_aws).state,
            Readiness::WillPrompt
        );
        let headless = secret_condition(&op, HEADLESS, &no_aws);
        assert_eq!(headless.state, Readiness::Ready);
        assert!(!headless.reason.contains("op://"), "{}", headless.reason);
        let literal = SecretRef::Literal("value".into());
        assert_eq!(
            secret_condition(&literal, PROMPTING, &no_aws).state,
            Readiness::Ready
        );
        let aws = SecretRef::parse("aws-ssm://ops/kurama/key").unwrap();
        let through = secret_condition(&aws, HEADLESS, &|profile| Condition {
            state: Readiness::NeedsHuman,
            reason: profile.into(),
            next_actions: vec![],
        });
        assert_eq!(
            (through.state, through.reason.as_str()),
            (Readiness::NeedsHuman, "ops")
        );
    }

    #[test]
    fn source_readiness_of_a_dependent_source_is_its_least_ready_need() {
        let needs_human = ProfileStatus {
            needs_human: true,
            ..profile(SessionState::Missing)
        };
        let rows = [
            aws_readiness(&needs_human, PROMPTING, now()),
            aws_readiness(&profile(SessionState::NotRequired), PROMPTING, now()).row_named("dev"),
        ];
        let api = dependent_readiness(
            "svc",
            "api",
            vec![named(&rows, "aws", "dev"), named(&rows, "aws", "ops")],
            "no credential",
        );
        assert_eq!(api.state, Readiness::NeedsHuman);
        assert_eq!(api.next_actions, ["kurama login ops"]);
        assert!(api.reason.starts_with("through aws ops:"), "{}", api.reason);
        let missing = dependent_readiness("svc", "api", vec![named(&rows, "aws", "gone")], "-");
        assert_eq!(missing.state, Readiness::Misconfigured);
        let alone = dependent_readiness("svc", "api", vec![], "no credential");
        assert_eq!(
            (alone.state, alone.reason.as_str()),
            (Readiness::Ready, "no credential")
        );
    }

    impl SourceReadiness {
        fn row_named(self, name: &str) -> Self {
            Self {
                name: name.into(),
                ..self
            }
        }
    }
}
