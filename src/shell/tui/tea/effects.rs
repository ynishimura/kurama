//! TUI Effects - Side effects as data
//!
//! Effects represent all side effects that need to be performed.
//! They are returned by the pure `update` function and executed by the runtime.

use super::connect_aws::ConnectAwsEffect;
use crate::domain::functions::preset_render::PresetRequest;
use crate::domain::types::preset::Preset;

/// All possible effects in the TUI application
#[derive(Clone)]
pub enum TuiEffect {
    /// Read every row of the list, again or for the first time
    LoadRows,

    /// Assume role for a profile
    AssumeRole(AssumeRoleEffect),

    /// Generate console URL
    GenerateConsoleUrl(ConsoleUrlEffect),

    /// Drop the running request and whatever it answers
    StopRequest,

    /// Open URL in browser
    OpenBrowser { url: String },

    /// Read the palette's operations (descriptions on disk only) and the
    /// explorer's history
    ReadPaletteFiles,

    /// Plan a provider with the answers so far; nothing is written
    PlanProvider {
        preset: &'static Preset,
        request: PresetRequest,
    },

    /// Send the first read of the last plan with the key that was pasted. The
    /// key stays in the model, where the runtime takes it from
    TryKey,

    /// Write the sections of the last plan, and keep a key that was pasted
    SaveProvider,

    /// A step of the dialog that connects AWS
    ConnectAws(ConnectAwsEffect),

    /// Write credentials to environment
    WriteCredentials(WriteCredentialsEffect),

    /// Show notification
    ShowNotification(NotificationEffect),

    /// Log a debug message
    Log(LogEffect),

    /// Exit the application
    Exit,
}

impl std::fmt::Debug for TuiEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LoadRows => f.write_str("LoadRows"),
            Self::ReadPaletteFiles => f.write_str("ReadPaletteFiles"),
            Self::StopRequest => f.write_str("StopRequest"),
            Self::AssumeRole(effect) => f.debug_tuple("AssumeRole").field(effect).finish(),
            Self::GenerateConsoleUrl(effect) => {
                f.debug_tuple("GenerateConsoleUrl").field(effect).finish()
            }
            Self::OpenBrowser { url: _ } => f
                .debug_struct("OpenBrowser")
                .field("url", &"[REDACTED]")
                .finish(),
            // The answers are the person's own.
            Self::PlanProvider { preset, request: _ } => f
                .debug_struct("PlanProvider")
                .field("preset", &preset.id)
                .field("request", &"[REDACTED]")
                .finish(),
            Self::TryKey => f.write_str("TryKey"),
            Self::SaveProvider => f.write_str("SaveProvider"),
            Self::ConnectAws(effect) => f.debug_tuple("ConnectAws").field(effect).finish(),
            Self::WriteCredentials(effect) => {
                f.debug_tuple("WriteCredentials").field(effect).finish()
            }
            Self::ShowNotification(effect) => {
                f.debug_tuple("ShowNotification").field(effect).finish()
            }
            Self::Log(effect) => f.debug_tuple("Log").field(effect).finish(),
            Self::Exit => f.write_str("Exit"),
        }
    }
}

/// Effect for assuming a role
#[derive(Clone, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct AssumeRoleEffect {
    pub profile_name: String,
    pub mfa_token: Option<String>,
    #[zeroize(skip)]
    pub readonly: bool,
}

impl std::fmt::Debug for AssumeRoleEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssumeRoleEffect")
            .field("profile_name", &self.profile_name)
            .field("mfa_token", &self.mfa_token.as_ref().map(|_| "[REDACTED]"))
            .field("readonly", &self.readonly)
            .finish()
    }
}

/// Effect for generating console URL
#[derive(Debug, Clone)]
pub struct ConsoleUrlEffect {
    pub credentials: CredentialsForConsole,
    pub region: Option<String>,
}

/// Credentials needed for console URL generation
#[derive(Clone, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct CredentialsForConsole {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
}

impl std::fmt::Debug for CredentialsForConsole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialsForConsole")
            .field("access_key_id", &"[REDACTED]")
            .field("secret_access_key", &"[REDACTED]")
            .field("session_token", &"[REDACTED]")
            .finish()
    }
}

/// Effect for writing credentials
#[derive(Clone, PartialEq, Eq)]
pub struct WriteCredentialsEffect {
    pub profile_name: String,
    pub credentials: CredentialsToWrite,
    pub readonly: bool,
}

impl std::fmt::Debug for WriteCredentialsEffect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteCredentialsEffect")
            .field("profile_name", &self.profile_name)
            .field("credentials", &self.credentials)
            .field("readonly", &self.readonly)
            .finish()
    }
}

/// Credentials to write
#[derive(Clone, PartialEq, Eq, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct CredentialsToWrite {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
    #[zeroize(skip)]
    pub region: Option<String>,
    #[zeroize(skip)]
    pub expiration: Option<crate::domain::types::Timestamp>,
}

impl std::fmt::Debug for CredentialsToWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialsToWrite")
            .field("access_key_id", &"[REDACTED]")
            .field("secret_access_key", &"[REDACTED]")
            .field("session_token", &"[REDACTED]")
            .field("region", &self.region)
            .field("expiration", &self.expiration)
            .finish()
    }
}

/// Effect for showing notification
#[derive(Debug, Clone)]
pub struct NotificationEffect {
    pub message: String,
}

/// Effect for logging a debug message
#[derive(Debug, Clone)]
pub struct LogEffect {
    pub message: String,
}

impl TuiEffect {
    /// Create a debug log effect
    pub fn debug(message: impl Into<String>) -> Self {
        TuiEffect::Log(LogEffect {
            message: message.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_bearing_effects_debug_are_redacted() {
        let effects = [
            TuiEffect::AssumeRole(AssumeRoleEffect {
                profile_name: "prod".into(),
                mfa_token: Some("mfa-token".into()),
                readonly: false,
            }),
            TuiEffect::WriteCredentials(WriteCredentialsEffect {
                profile_name: "prod".into(),
                credentials: CredentialsToWrite {
                    access_key_id: "ASIA123".into(),
                    secret_access_key: "secret-access-key".into(),
                    session_token: Some("session-token".into()),
                    region: None,
                    expiration: None,
                },
                readonly: false,
            }),
            TuiEffect::GenerateConsoleUrl(ConsoleUrlEffect {
                credentials: CredentialsForConsole {
                    access_key_id: "ASIA123".into(),
                    secret_access_key: "secret-access-key".into(),
                    session_token: Some("session-token".into()),
                },
                region: None,
            }),
            TuiEffect::OpenBrowser {
                url: "https://signin.aws.amazon.com/federation?SigninToken=session-token".into(),
            },
        ];

        for effect in effects {
            let debug = format!("{effect:?}");
            assert!(!debug.contains("mfa-token"));
            assert!(!debug.contains("secret-access-key"));
            assert!(!debug.contains("session-token"));
        }
    }
}
