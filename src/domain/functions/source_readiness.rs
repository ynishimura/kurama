//! Whether each configured source can be used right now without a person, from what `status` already read; no I/O.
use crate::domain::functions::auth_status::{AuthStatus, PastedKey, TokenState};
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::profile_status::{ProfileStatus, SessionState, describe_remaining};
use crate::domain::types::{
    AuthSource, NotKept, ProfileAuth, Remedy, SecretRef, SigningKeys, SsoLogin, Timestamp,
};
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

/// What a read from 1Password takes.
#[derive(Clone, Debug)]
pub enum OnePassword {
    /// Nobody: there is a service account token in the environment, or in the
    /// keychain entry the configuration names, which this build may read.
    Headless,
    /// A person who approves it.
    Prompts,
    /// The CLI at this path, which is not there or no program.
    NoCli(String),
}

impl OnePassword {
    fn condition(&self, what: &str) -> Condition {
        let (state, reason) = match self {
            Self::Headless => (
                Readiness::Ready,
                format!("{what} come from 1Password with the service account"),
            ),
            Self::Prompts => (
                Readiness::WillPrompt,
                format!("reading {what} from 1Password asks a person to approve"),
            ),
            Self::NoCli(path) => (
                Readiness::NeedsHuman,
                format!(
                    "{what} come from 1Password, whose CLI ({path}) cannot be started: install it, or set [onepassword] cli_path"
                ),
            ),
        };
        Condition {
            state,
            reason,
            next_actions: vec![],
        }
    }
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

    /// What a source that goes through `row` needs. `kurama env` gives other
    /// programs the credentials; kurama itself does not read them back.
    fn of(row: &SourceReadiness) -> Self {
        let env = env(&row.name);
        let next_actions = row.next_actions.iter().filter(|action| **action != env);
        Self {
            state: row.state,
            reason: format!("through {} {}: {}", row.kind, row.name, row.reason),
            next_actions: next_actions.cloned().collect(),
        }
    }

    /// The least ready of `self` and `other`; its reason explains the state,
    /// and every action either needs is kept once. Of two that are as ready the
    /// reason is that of `self`.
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

fn env(name: &str) -> String {
    format!("kurama env {}", shell_quote(name))
}

/// `kurama login` keeps the MFA session for the runs after it. Where nothing
/// keeps it, `kurama env` gives a shell the credentials.
fn authenticate(status: &ProfileStatus) -> Vec<String> {
    match status.session {
        SessionState::CacheDisabled | SessionState::NotKept(NotKept::KernelRefused) => {
            vec![env(&status.name)]
        }
        SessionState::NotKept(reason) => reason.next_actions(&shell_quote(&status.name)),
        _ => login(&status.name),
    }
}

/// An agent's run goes on without the entry, as nobody is there to allow it.
fn macos_asks(entry: &str) -> String {
    format!("macOS asks a person before this build of kurama reads {entry}")
}

/// The end of a reason that waits for a person: what `not_kept` asks of them.
fn next_step(not_kept: Option<NotKept>, name: &str) -> String {
    not_kept
        .map(|reason| format!("; {}", reason.next_step(&shell_quote(name))))
        .unwrap_or_default()
}

/// What MFA takes and, unless a cached MFA session signs in their place, what
/// the keys that sign for the profile take.
pub fn aws_readiness(
    status: &ProfileStatus,
    one_password: &OnePassword,
    now: Timestamp,
) -> SourceReadiness {
    let name = &status.name;
    let (why, not_kept) = match &status.session {
        SessionState::StoredUnreadable => (macos_asks("the cached MFA session"), None),
        SessionState::Unreadable(why) => (
            format!("the cached MFA session cannot be read ({why})"),
            None,
        ),
        SessionState::CacheDisabled => ("the MFA session cache is disabled".into(), None),
        SessionState::NotKept(reason) => {
            (format!("no MFA session is kept ({reason})"), Some(*reason))
        }
        _ => ("no MFA session is cached".into(), None),
    };
    let next = next_step(not_kept, name);
    let (condition, mut expires_at) = match &status.session {
        SessionState::NotRequired | SessionState::Sso(_) | SessionState::Unusable => (
            Condition::ready(match status.auth {
                ProfileAuth::Role(_) | ProfileAuth::SdkRole(_) => {
                    "no MFA: the role is assumed as is"
                }
                ProfileAuth::Sso(_) => "no MFA: IAM Identity Center gives the role",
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
        _ if status.needs_code => (
            Condition {
                state: Readiness::NeedsHuman,
                reason: format!("MFA is required, {why} and only a person has the code{next}"),
                next_actions: authenticate(status),
            },
            None,
        ),
        _ if matches!(one_password, OnePassword::Headless) => (
            Condition::ready(format!(
                "{why}; the TOTP comes from 1Password with the service account"
            )),
            None,
        ),
        _ => (
            Condition {
                state: Readiness::WillPrompt,
                reason: format!(
                    "{why}; reading the TOTP from 1Password asks a person to approve{next}"
                ),
                next_actions: authenticate(status),
            },
            None,
        ),
    };
    let condition = match (&status.keys, status.lack()) {
        _ if expires_at.is_some() => condition,
        (_, Some(lack)) => {
            let lacking = Condition {
                state: Readiness::NeedsHuman,
                reason: lack.reason,
                next_actions: lack.remedy.iter().map(Remedy::command).collect(),
            };
            // No command mends an AWS file, a login neither: it takes the keys
            // too.
            if lacking.next_actions.is_empty() {
                lacking
            } else {
                lacking.and(condition)
            }
        }
        (SigningKeys::Sso { login, .. }, None) => Condition::ready(match login {
            SsoLogin::Valid { expires_at: ends } => {
                expires_at = Some(ends.utc_seconds());
                format!(
                    "IAM Identity Center login valid for {}",
                    describe_remaining(*ends, now)
                )
            }
            _ => "the next run renews the IAM Identity Center login, which has ended".into(),
        })
        .and(condition),
        // A login takes the keys too: without the CLI that is what to mend first.
        (SigningKeys::OnePassword, None) if matches!(one_password, OnePassword::NoCli(_)) => {
            one_password.condition("the keys").and(condition)
        }
        (SigningKeys::OnePassword, None) => condition.and(one_password.condition("the keys")),
        _ => condition,
    };
    condition.row(name, "aws", expires_at)
}

/// What reading a configured secret takes: 1Password for `op://`, the role of
/// an AWS profile for `aws-*://`.
pub fn secret_condition(
    secret: &SecretRef,
    one_password: &OnePassword,
    aws: &dyn Fn(&str) -> Condition,
) -> Condition {
    match secret {
        SecretRef::OnePassword(_) => one_password.condition("its secrets"),
        SecretRef::Aws(reference) => aws(&reference.aws_profile),
        SecretRef::Keychain(_) => unreachable!("an [auth.*] alone names one, and its status says"),
    }
}

/// What the key a person pastes for the source `name` takes.
fn pasted_condition(name: &str, pasted: &PastedKey) -> Condition {
    let (reason, next_actions) = match pasted {
        PastedKey::Kept => return Condition::ready("the pasted key is kept on this machine"),
        PastedKey::Missing => (
            "no key is kept, and only a person has it".to_owned(),
            login(name),
        ),
        PastedKey::StoredUnreadable => (macos_asks("the pasted key"), login(name)),
        PastedKey::Unreadable(why) => (why.clone(), login(name)),
        PastedKey::NoStore(why) => (why.clone(), vec![]),
    };
    Condition {
        state: Readiness::NeedsHuman,
        reason,
        next_actions,
    }
}

pub fn auth_readiness(
    source: &AuthSource,
    status: &AuthStatus,
    one_password: &OnePassword,
    aws: &dyn Fn(&str) -> Condition,
    now: Timestamp,
) -> SourceReadiness {
    let name = source.name();
    let read = |secret: &SecretRef| match &status.pasted {
        Some(pasted) => pasted_condition(name, pasted),
        None => secret_condition(secret, one_password, aws),
    };
    let client = match source {
        AuthSource::Token(issued) => {
            return Condition::ready("the credential is read from its reference on each call")
                .and(read(&issued.token))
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
        Some(secret) => read(secret),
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
            let not_kept = match token {
                TokenState::NotKept(reason) => Some(*reason),
                _ => None,
            };
            let why = match token {
                TokenState::Expired { .. } => "the token expired and there is no refresh token",
                TokenState::StoredUnreadable => &macos_asks("the stored token"),
                TokenState::Unreadable(why) => &format!("the stored token cannot be read ({why})"),
                TokenState::OtherConfiguration => {
                    "the stored token was not issued under the current configuration"
                }
                TokenState::NotKept(reason) => &format!("no token is kept ({reason})"),
                _ => "no token is stored",
            };
            let condition = if client.grant_type.needs_human() {
                let login = Condition {
                    state: Readiness::NeedsHuman,
                    reason: format!(
                        "{why}; the {} grant needs a person to log in{}",
                        client.grant_type.as_str(),
                        next_step(not_kept, name)
                    ),
                    next_actions: match not_kept {
                        Some(reason) => reason.next_actions(&shell_quote(name)),
                        None => login(name),
                    },
                };
                // The login reads the secret of the client before anything else.
                secret().and(login)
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
            next_actions: vec!["kurama status".into()],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{GrantType, OAuthClientConfig, TokenPlacement, TokenSourceConfig};

    fn now() -> Timestamp {
        crate::domain::types::Timestamp::parse_rfc3339("2030-01-01T00:00:00Z").unwrap()
    }

    fn profile(session: SessionState) -> ProfileStatus {
        ProfileStatus {
            name: "ops".into(),
            auth: ProfileAuth::IamUser,
            region: None,
            mfa_serial: Some("arn:mfa".into()),
            external_id: None,
            active: false,
            session,
            keys: SigningKeys::Sdk,
            needs_code: false,
        }
    }

    /// Every row these tests make: `status` calls a person where it does.
    fn row_of(
        status: &ProfileStatus,
        keys: SigningKeys,
        one_password: &OnePassword,
        now: Timestamp,
    ) -> SourceReadiness {
        let status = ProfileStatus {
            keys,
            ..status.clone()
        };
        let row = aws_readiness(&status, one_password, now);
        let needs_human = row.state == Readiness::NeedsHuman;
        assert_eq!(status.needs_human(), needs_human, "{row:?}");
        row
    }

    const HEADLESS: &OnePassword = &OnePassword::Headless;
    const PROMPTING: &OnePassword = &OnePassword::Prompts;

    /// An agent hands the command to a person, who runs it as it is.
    #[test]
    fn a_next_action_quotes_a_name_that_holds_a_space() {
        for (session, command) in [
            (SessionState::Missing, "kurama login 'dev team'"),
            (SessionState::CacheDisabled, "kurama env 'dev team'"),
        ] {
            let status = ProfileStatus {
                name: "dev team".into(),
                needs_code: true,
                ..profile(session)
            };
            let readiness = row_of(&status, SigningKeys::Sdk, PROMPTING, now());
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
        let ready = row_of(&user, SigningKeys::Sdk, PROMPTING, now());
        assert_eq!(ready.state, Readiness::Ready);
        assert_eq!(
            ready.reason,
            "no MFA: the IAM user's long-term keys are used as they are"
        );
        let role = ProfileStatus {
            auth: ProfileAuth::Role("arn:aws:iam::123456789012:role/Ops".into()),
            ..user
        };
        assert_eq!(
            row_of(&role, SigningKeys::Sdk, PROMPTING, now()).reason,
            "no MFA: the role is assumed as is"
        );
    }

    #[test]
    fn an_sso_login_decides_for_its_profile_and_for_a_role_that_goes_through_it() {
        let login_command = "kurama login 'corp a'";
        let ends = now() + crate::domain::types::TimeDelta::minutes(59);
        for (login, state, reason, expires_at) in [
            (
                SsoLogin::Valid { expires_at: ends },
                Readiness::Ready,
                "IAM Identity Center login valid for 59m",
                Some(ends.utc_seconds()),
            ),
            (
                SsoLogin::Expired { renewable: true },
                Readiness::Ready,
                "the next run renews the IAM Identity Center login, which has ended",
                None,
            ),
            (
                SsoLogin::Expired { renewable: false },
                Readiness::NeedsHuman,
                "the IAM Identity Center login of profile corp a has ended",
                None,
            ),
            (
                SsoLogin::Missing,
                Readiness::NeedsHuman,
                "profile corp a is not logged in to IAM Identity Center",
                None,
            ),
        ] {
            for session in [SessionState::Sso(login), SessionState::NotRequired] {
                let keys = SigningKeys::Sso {
                    profile: "corp a".into(),
                    account_id: String::new(),
                    role_name: String::new(),
                    portal: Default::default(),
                    login,
                };
                let row = row_of(&profile(session), keys, PROMPTING, now());
                assert_eq!((row.state, row.reason.as_str()), (state, reason));
                assert_eq!(row.expires_at, expires_at);
                let actions = (state != Readiness::Ready).then_some(login_command);
                assert_eq!(row.next_actions, Vec::from_iter(actions));
            }
        }
    }

    #[test]
    fn source_readiness_of_a_profile_follows_its_mfa_session() {
        let valid = row_of(
            &profile(SessionState::Valid {
                expires_at: now() + crate::domain::types::TimeDelta::minutes(90),
            }),
            SigningKeys::OnePassword,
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
                needs_code: needs_human,
                ..profile(session)
            };
            let row = row_of(&status, SigningKeys::Sdk, one_password, now());
            assert_eq!(row.state, state, "{row:?}");
            assert_eq!(row.next_actions, actions);
        }
        let without_mfa = row_of(
            &profile(SessionState::NotRequired),
            SigningKeys::Sdk,
            PROMPTING,
            now(),
        );
        assert_eq!(without_mfa.state, Readiness::Ready);
    }

    /// An agent's run asks nobody: it does without the entry, and only where
    /// it gets nothing else a person has to allow it.
    #[test]
    fn an_entry_macos_asks_about_waits_for_a_person_who_alone_can_replace_it() {
        for (needs_code, one_password, state, actions) in [
            (
                true,
                HEADLESS,
                Readiness::NeedsHuman,
                &["kurama login ops"][..],
            ),
            (false, HEADLESS, Readiness::Ready, &[]),
        ] {
            let ops = ProfileStatus {
                needs_code,
                ..profile(SessionState::StoredUnreadable)
            };
            let row = row_of(&ops, SigningKeys::Sdk, one_password, now());
            assert_eq!(row.state, state, "{row:?}");
            assert_eq!(row.next_actions, actions);
            assert!(
                row.reason.contains(
                    "macOS asks a person before this build of kurama reads the cached MFA session"
                ),
                "{row:?}"
            );
        }
        for (grant, state, actions) in [
            (
                GrantType::AuthorizationCode,
                Readiness::NeedsHuman,
                &["kurama login gh"][..],
            ),
            (GrantType::ClientCredentials, Readiness::Ready, &[]),
        ] {
            let stored = status(TokenState::StoredUnreadable);
            let row = auth_readiness(&oauth(grant, None), &stored, HEADLESS, &no_aws, now());
            assert_eq!(row.state, state, "{row:?}");
            assert_eq!(row.next_actions, actions);
            assert!(
                row.reason.starts_with(
                    "macOS asks a person before this build of kurama reads the stored token; "
                ),
                "{row:?}"
            );
        }
    }

    /// A login that cannot read the keys, or the secret of its client, ends
    /// there: the reason is the missing CLI, and the login is the step after it.
    #[test]
    fn without_its_cli_1password_is_the_reason_before_a_login() {
        let no_cli = OnePassword::NoCli("/nonexistent/op".into());
        let ops = ProfileStatus {
            needs_code: true,
            ..profile(SessionState::Missing)
        };
        let row = row_of(&ops, SigningKeys::OnePassword, &no_cli, now());
        assert_eq!(row.state, Readiness::NeedsHuman);
        assert!(row.reason.contains("(/nonexistent/op)"), "{row:?}");
        assert_eq!(row.next_actions, ["kurama login ops"]);
        let row = row_of(&ops, SigningKeys::Sdk, &no_cli, now());
        assert!(row.reason.contains("only a person has the code"), "{row:?}");
        assert_eq!(row.next_actions, ["kurama login ops"]);
        let source = oauth(
            GrantType::AuthorizationCode,
            Some(SecretRef::OnePassword("op://v/i/f".into())),
        );
        let row = auth_readiness(
            &source,
            &status(TokenState::Missing),
            &no_cli,
            &no_aws,
            now(),
        );
        assert!(row.reason.contains("(/nonexistent/op)"), "{row:?}");
        assert_eq!(row.next_actions, ["kurama login gh"]);
    }

    /// The keys that sign can only make a row worse.
    #[test]
    fn a_profile_is_held_to_the_keys_that_sign_for_it() {
        use Readiness::{NeedsHuman, Ready, WillPrompt};
        let missing = |name: &str| SigningKeys::Missing(name.into());
        let (without_mfa, mfa) = (SessionState::NotRequired, SessionState::Missing);
        let for_both = ["aws configure --profile 'a b'", "kurama login ops"];
        for (session, keys, one_password, state, actions) in [
            (
                &without_mfa,
                SigningKeys::OnePassword,
                HEADLESS,
                Ready,
                &[][..],
            ),
            (
                &without_mfa,
                SigningKeys::OnePassword,
                PROMPTING,
                WillPrompt,
                &[],
            ),
            (
                &without_mfa,
                missing("default"),
                HEADLESS,
                NeedsHuman,
                &["aws configure"],
            ),
            (&mfa, missing("a b"), PROMPTING, NeedsHuman, &for_both),
            (
                &mfa,
                SigningKeys::Unusable("rename it".into()),
                PROMPTING,
                NeedsHuman,
                &[],
            ),
        ] {
            let row = row_of(&profile(session.clone()), keys, one_password, now());
            assert_eq!(row.state, state, "{row:?}");
            assert_eq!(row.next_actions, actions);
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
            pasted: None,
            active: false,
            needs_human: false,
        }
    }

    fn no_aws(_: &str) -> Condition {
        unreachable!("no AWS reference here")
    }

    /// The state, and what a person runs, of a source that reads a pasted key.
    #[test]
    fn source_readiness_follows_a_pasted_key() {
        let pasted = SecretRef::Keychain("gh".into());
        let token = AuthSource::Token(TokenSourceConfig {
            name: "gh".into(),
            token: pasted.clone(),
            placement: TokenPlacement::Query { param: "k".into() },
            env_var: "GH".into(),
        });
        let machine = oauth(GrantType::ClientCredentials, Some(pasted.clone()));
        let person = oauth(GrantType::AuthorizationCode, Some(pasted));
        let login = &["kurama login gh"][..];
        for (key, state, reason, actions) in [
            (PastedKey::Kept, Readiness::Ready, "", &[][..]),
            (
                PastedKey::Missing,
                Readiness::NeedsHuman,
                "no key is kept",
                login,
            ),
            (
                PastedKey::StoredUnreadable,
                Readiness::NeedsHuman,
                "macOS asks a person before this build of kurama reads the pasted key",
                login,
            ),
            (
                PastedKey::Unreadable("it is locked".into()),
                Readiness::NeedsHuman,
                "it is locked",
                login,
            ),
            (
                PastedKey::NoStore("no store".into()),
                Readiness::NeedsHuman,
                "no store",
                &[],
            ),
        ] {
            let status = AuthStatus {
                pasted: Some(key),
                ..status(TokenState::Missing)
            };
            for source in [&token, &machine] {
                let row = auth_readiness(source, &status, PROMPTING, &no_aws, now());
                assert_eq!(row.state, state, "{row:?}");
                assert!(row.reason.contains(reason), "{row:?}");
                assert_eq!(row.next_actions, actions);
            }
            let row = auth_readiness(&person, &status, PROMPTING, &no_aws, now());
            assert_eq!(row.state, Readiness::NeedsHuman);
            assert_eq!(row.next_actions, login);
        }
    }

    #[test]
    fn source_readiness_of_an_oauth_source_names_the_login_it_waits_for() {
        let code = oauth(GrantType::AuthorizationCode, None);
        for token in [
            TokenState::Missing,
            TokenState::Expired { refreshable: false },
            TokenState::Unreadable("why".into()),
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

    /// Where nothing is kept, the row says why and names what does change it;
    /// what gets a new credential on every call needs no store.
    #[test]
    fn source_readiness_without_a_store_says_why_and_what_changes_it() {
        for reason in [
            NotKept::NotOptedIn,
            NotKept::OutOfReach("SSH_CONNECTION is set"),
            NotKept::NoUnlockedKeyring,
        ] {
            let session = profile(SessionState::NotKept(reason));
            let without_a_code = ProfileStatus {
                needs_code: true,
                ..session.clone()
            };
            let token = status(TokenState::NotKept(reason));
            let auth =
                |grant| auth_readiness(&oauth(grant, None), &token, HEADLESS, &no_aws, now());
            for (row, state) in [
                (
                    row_of(&without_a_code, SigningKeys::Sdk, PROMPTING, now()),
                    Readiness::NeedsHuman,
                ),
                (auth(GrantType::AuthorizationCode), Readiness::NeedsHuman),
                (
                    row_of(&session, SigningKeys::OnePassword, PROMPTING, now()),
                    Readiness::WillPrompt,
                ),
            ] {
                assert_eq!(row.state, state, "{row:?}");
                assert!(row.reason.contains(&reason.to_string()), "{row:?}");
                assert!(
                    row.reason.ends_with(&reason.next_step(&row.name)),
                    "{row:?}"
                );
                assert_eq!(row.next_actions, reason.next_actions(&row.name));
            }
            for row in [
                row_of(&session, SigningKeys::OnePassword, HEADLESS, now()),
                auth(GrantType::ClientCredentials),
            ] {
                assert_eq!(row.state, Readiness::Ready, "{row:?}");
                assert!(row.reason.contains(&reason.to_string()), "{row:?}");
                assert!(row.next_actions.is_empty(), "{row:?}");
            }
        }
    }

    /// Where no run finds a login, `kurama env` ends somewhere for the AWS
    /// profile alone: other programs use its credentials, kurama does not.
    #[test]
    fn a_shell_with_the_credentials_is_a_next_action_of_the_aws_profile_only() {
        let nowhere = NotKept::KernelRefused;
        for session in [SessionState::CacheDisabled, SessionState::NotKept(nowhere)] {
            let profile = ProfileStatus {
                needs_code: true,
                ..profile(session)
            };
            let rows = [row_of(&profile, SigningKeys::Sdk, PROMPTING, now())];
            assert_eq!(rows[0].next_actions, ["kurama env ops"]);
            let api = dependent_readiness("svc", "api", vec![named(&rows, "aws", "ops")], "");
            assert_eq!(api.state, Readiness::NeedsHuman);
            assert!(api.next_actions.is_empty(), "{api:?}");
        }
        let grant = oauth(GrantType::AuthorizationCode, None);
        let token = status(TokenState::NotKept(nowhere));
        let row = auth_readiness(&grant, &token, HEADLESS, &no_aws, now());
        assert_eq!(row.state, Readiness::NeedsHuman);
        assert!(row.next_actions.is_empty(), "{row:?}");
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
            needs_code: true,
            ..profile(SessionState::Missing)
        };
        let rows = [
            row_of(&needs_human, SigningKeys::Sdk, PROMPTING, now()),
            row_of(
                &profile(SessionState::NotRequired),
                SigningKeys::Sdk,
                PROMPTING,
                now(),
            )
            .row_named("dev"),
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
