//! TUI Messages - User inputs and async operation results
//!
//! Messages represent all events that can affect the application state.
//! They are processed by the pure `update` function.

use crate::domain::Credentials;
use crate::domain::functions::profile_status::{ProfileStatus, describe_session};
use crate::domain::types::{KeysLack, ProfileAuth, Timestamp};
use crate::shell::tui::clicks::ClickTarget;
use crossterm::event::KeyEvent;

/// All possible messages in the TUI application
#[derive(Debug, Clone)]
pub enum TuiMessage {
    /// Keyboard input event
    Key(KeyEvent),

    /// A click, by what it selects
    Clicked(ClickTarget),

    /// Terminal resize event
    Resize,

    /// The clock, read by the runtime at start and on every tick
    Tick(Timestamp),

    /// Profile loading completed
    ProfilesLoaded(ProfilesLoadedResult),

    /// Assume role operation completed
    AssumeRoleCompleted(AssumeRoleResult),

    /// Console URL generation completed
    ConsoleUrlGenerated(ConsoleUrlResult),

    /// The URL opener finished
    BrowserOpened(BrowserOpenResult),

    /// The rows of the Auth, API, DB and Data tabs
    SourcesLoaded(super::sources::Sources),

    /// What the palette lists and ranks from the files on disk
    PaletteFilesRead(super::palette::PaletteFiles),

    /// What the answers of the dialog that adds a provider lead to
    ProviderPlanned(super::add_provider::PlannedProvider),

    /// The previewed sections were written and the rows read again, or why
    /// not
    ProviderSaved(Result<Option<&'static str>, String>),
}

/// Result of loading profiles
#[derive(Debug, Clone)]
pub struct ProfilesLoadedResult {
    pub profiles: Result<Vec<ProfileRow>, String>,
}

/// One row of the home screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    pub name: String,
    /// Provider kind; every AWS profile is `aws`.
    pub kind: &'static str,
    /// Session column, as in `kurama status`: `-`, `none`, `valid (11h 59m)`, ...
    pub session: String,
    /// When the cached MFA session or the SSO login ends, for a usable one.
    pub session_expires_at: Option<Timestamp>,
    /// The shell holds this profile's credentials (`KURAMA_AWS`).
    pub active: bool,
    pub auth: ProfileAuth,
    pub region: Option<String>,
    pub mfa_serial: Option<String>,
    pub external_id: Option<String>,
    /// Why Enter gets no credentials until a person acts.
    pub lack: Option<KeysLack>,
    /// Enter will ask for an MFA code: no usable session, and 1Password has
    /// no item for the device.
    pub needs_code: bool,
}

impl ProfileRow {
    pub fn from_status(status: &ProfileStatus, now: Timestamp) -> Self {
        Self {
            name: status.name.clone(),
            kind: "aws",
            session: describe_session(&status.session, now),
            session_expires_at: status.session.expires_at(),
            active: status.active,
            auth: status.auth.clone(),
            region: status.region.clone(),
            mfa_serial: status.mfa_serial.clone(),
            external_id: status.external_id.clone(),
            lack: status.lack(),
            needs_code: status.needs_code,
        }
    }
}

/// Result of assume role operation
#[derive(Debug, Clone)]
pub struct AssumeRoleResult {
    pub profile_name: String,
    pub result: Result<CredentialsInfo, AssumeRoleError>,
}

/// Credentials information for display
#[derive(Debug, Clone)]
pub struct CredentialsInfo {
    pub credentials: Credentials,
    pub region: Option<String>,
}

/// Why a person has to type a code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CodeAsked {
    #[default]
    NoSession,
    /// AWS did not accept the code typed before.
    CodeRejected,
    /// AWS denied the role to the cached session.
    RoleDenied,
}

/// Assume role error types
#[derive(Debug, Clone)]
pub enum AssumeRoleError {
    /// A person has to type a code.
    MfaRequired { serial: String, why: CodeAsked },
    /// A person has to sign in to IAM Identity Center for this profile, which
    /// gives the keys.
    SignInNeeded { login: String },
    /// Generic error
    Failed { message: String },
}

/// Result of console URL generation. The URL signs its holder in, so
/// `Debug` hides it, as `TuiEffect::OpenBrowser` does.
#[derive(Clone)]
pub struct ConsoleUrlResult {
    pub result: Result<String, String>,
}

impl std::fmt::Debug for ConsoleUrlResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let result = self.result.as_ref().map(|_| "[REDACTED]");
        f.debug_struct("ConsoleUrlResult")
            .field("result", &result)
            .finish()
    }
}

/// Result of handing the console URL to the URL opener
#[derive(Debug, Clone)]
pub struct BrowserOpenResult {
    pub result: Result<(), String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::profile_status::SessionState;

    #[test]
    fn debug_of_a_generated_console_url_hides_it() {
        let generated = ConsoleUrlResult {
            result: Ok("https://signin.example/login?SigninToken=secret-token".into()),
        };
        let debug = format!("{generated:?}");
        assert!(!debug.contains("secret-token"), "{debug}");
        assert!(debug.contains("[REDACTED]"), "{debug}");
        let failed = ConsoleUrlResult {
            result: Err("Failed to get federation token: status 403".into()),
        };
        assert!(format!("{failed:?}").contains("status 403"));
    }

    #[test]
    fn row_shows_the_same_session_text_as_status() {
        let now = Timestamp::from_timestamp(1_800_000_000, 0).unwrap();
        let status = ProfileStatus {
            name: "ops-mfa".into(),
            auth: ProfileAuth::Role("arn:aws:iam::123456789012:role/Ops".into()),
            region: Some("ap-northeast-1".into()),
            mfa_serial: Some("arn:aws:iam::123456789012:mfa/agent".into()),
            external_id: Some("partner-1".into()),
            active: true,
            session: SessionState::Valid {
                expires_at: now + crate::domain::types::TimeDelta::minutes(90),
            },
            keys: crate::domain::types::SigningKeys::Sdk,
            needs_code: false,
        };
        assert_eq!(
            ProfileRow::from_status(&status, now),
            ProfileRow {
                name: "ops-mfa".into(),
                kind: "aws",
                session: "valid (1h 30m)".into(),
                session_expires_at: Some(now + crate::domain::types::TimeDelta::minutes(90)),
                active: true,
                auth: status.auth.clone(),
                region: Some("ap-northeast-1".into()),
                mfa_serial: Some("arn:aws:iam::123456789012:mfa/agent".into()),
                external_id: Some("partner-1".into()),
                lack: None,
                needs_code: false,
            }
        );
    }
}
