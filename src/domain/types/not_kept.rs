//! `NotKept`: why kurama keeps no session or token between two runs.

/// Why the store of sessions and tokens keeps nothing. The store decides it,
/// and `login`, `status` and the hints read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::VariantArray)]
pub enum NotKept {
    /// `[aws.session_cache] enabled = false`, on any system.
    Disabled,
    /// A Linux desktop on which `KURAMA_SECRET_SERVICE` is not `1`.
    NotOptedIn,
    /// A Linux run that no desktop session belongs to: over SSH, an agent's,
    /// without a terminal on stdin, or on a machine without a desktop.
    NoDesktopSession,
    /// `secret-tool`, or the `timeout` it runs under, is not installed.
    SecretToolMissing,
    /// The Linux keyring is locked, refused the request or did not answer.
    KeyringRefused,
}

impl NotKept {
    /// Stable identifier for JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::NotOptedIn => "not_opted_in",
            Self::NoDesktopSession => "no_desktop_session",
            Self::SecretToolMissing => "secret_tool_missing",
            Self::KeyringRefused => "keyring_refused",
        }
    }
}
