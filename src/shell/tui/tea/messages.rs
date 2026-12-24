//! TUI Messages - User inputs and async operation results
//!
//! Messages represent all events that can affect the application state.
//! They are processed by the pure `update` function.

use crate::domain::Credentials;
use crate::domain::types::Timestamp;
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

    /// The rows of the list were read
    RowsLoaded(super::home_list::LoadedRows),

    /// Assume role operation completed
    AssumeRoleCompleted(AssumeRoleResult),

    /// Console URL generation completed
    ConsoleUrlGenerated(ConsoleUrlResult),

    /// The URL opener finished
    BrowserOpened(BrowserOpenResult),

    /// What the palette lists and ranks from the files on disk
    PaletteFilesRead(super::palette::PaletteFiles),

    /// What the answers of the dialog that connects a provider lead to
    ProviderPlanned(super::add_provider::PlannedProvider),

    /// What the provider said of the pasted key, or why it was not asked
    KeyTried(Result<crate::shell::key_proof::Proof, String>),

    /// The previewed sections were written and the rows read again, or why
    /// not
    ProviderSaved(Result<Option<&'static str>, String>),

    /// What the dialog that connects AWS asked for
    ConnectAws(super::connect_aws::ConnectAwsAnswer),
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
    SignInNeeded { source: String },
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
}
