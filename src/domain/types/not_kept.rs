//! `NotKept`: why a run keeps no MFA session and no token for the next one, and what changes that.

/// The credential store decides it; `login`, `status`, the home screen and
/// the hints ask it for the words. `Display` is the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotKept {
    #[error("KURAMA_SECRET_SERVICE is not 1")]
    NotOptedIn,
    /// Nobody could have unlocked the desktop keyring for this run, or it is
    /// not this run's to use; `found` is what says so.
    #[error("{found}, so this run does not use the desktop keyring")]
    OutOfReach { found: &'static str, opted_in: bool },
    #[error("{0} is missing")]
    ToolMissing(&'static str),
    #[error("no keyring service (Secret Service) answers on the session bus")]
    NoKeyringService,
    #[error(
        "the Linux desktop keyring (Secret Service) is locked, refused the request or did not answer"
    )]
    KeyringRefused,
    /// The credential is longer than the bytes the store takes.
    #[error("the credential is longer than the {0} bytes the Linux desktop keyring takes")]
    TooLong(usize),
}

impl NotKept {
    /// Stable identifier for JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotOptedIn => "not_opted_in",
            Self::OutOfReach { .. } => "keyring_out_of_reach",
            Self::ToolMissing(_) => "tool_missing",
            Self::NoKeyringService => "no_keyring_service",
            Self::KeyringRefused => "keyring_refused",
            Self::TooLong(_) => "too_long",
        }
    }

    /// Whether the person asked for a store that then failed. Without that,
    /// keeping nothing is how the run is meant to be.
    pub fn is_failure(self) -> bool {
        match self {
            Self::NotOptedIn | Self::OutOfReach { .. } => false,
            Self::ToolMissing(_)
            | Self::NoKeyringService
            | Self::KeyringRefused
            | Self::TooLong(_) => true,
        }
    }

    /// Whether another run of a person who opted in may have kept something.
    pub fn may_hide_entries(self) -> bool {
        self.is_failure() || matches!(self, Self::OutOfReach { opted_in: true, .. })
    }

    /// What to do about it, for the source `name`.
    pub fn next_step(self, name: &str) -> String {
        let step = match self {
            Self::NotOptedIn => {
                "install libsecret-tools, unlock the Linux desktop keyring (Secret Service), export KURAMA_SECRET_SERVICE=1 and retry"
            }
            Self::ToolMissing(_) => "install libsecret-tools and GNU coreutils and retry",
            Self::NoKeyringService => "start a keyring service such as gnome-keyring and retry",
            Self::KeyringRefused => "unlock the Linux desktop keyring (Secret Service) and retry",
            Self::OutOfReach { .. } => {
                return format!(
                    "only a terminal of the Linux desktop reaches its keyring; elsewhere {}",
                    Self::log_in_again(name)
                );
            }
            Self::TooLong(_) => {
                return format!(
                    "ask for fewer scopes; until then {}",
                    Self::log_in_again(name)
                );
            }
        };
        step.to_owned()
    }

    fn log_in_again(name: &str) -> String {
        format!(
            "every run logs in again: a person runs each in a terminal, or `kurama env {name}` there once for a shell that has the credentials until they expire"
        )
    }

    /// The commands that change it for the source `name`, for an agent to
    /// hand to a person: a login only where the next run finds what it got.
    pub fn next_actions(self, name: &str) -> Vec<String> {
        let login = format!("kurama login {name}");
        match self {
            Self::NotOptedIn => vec!["export KURAMA_SECRET_SERVICE=1".into(), login],
            Self::ToolMissing(_) | Self::NoKeyringService | Self::KeyringRefused => vec![login],
            Self::OutOfReach { .. } | Self::TooLong(_) => vec![format!("kurama env {name}")],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REASONS: [NotKept; 7] = [
        NotKept::NotOptedIn,
        NotKept::OutOfReach {
            found: "SSH_CONNECTION is set",
            opted_in: false,
        },
        NotKept::OutOfReach {
            found: "KURAMA_AGENT is set",
            opted_in: true,
        },
        NotKept::ToolMissing("/usr/bin/secret-tool"),
        NotKept::NoKeyringService,
        NotKept::KeyringRefused,
        NotKept::TooLong(8192),
    ];

    /// Each is one line, and none names the macOS keychain: that store is
    /// always there.
    #[test]
    fn every_reason_has_its_own_words() {
        let texts: std::collections::BTreeSet<String> =
            REASONS.iter().map(ToString::to_string).collect();
        assert_eq!(texts.len(), REASONS.len());
        for reason in REASONS {
            for text in [reason.to_string(), reason.next_step("ops")] {
                assert!(!text.contains('\n') && !text.contains("keychain"), "{text}");
            }
        }
    }

    /// A login is offered where the run after it finds what it got; where it
    /// does not, the person would be sent to the same answer again.
    #[test]
    fn a_login_is_a_next_action_only_where_it_is_kept() {
        for reason in REASONS {
            let kept_after = !reason.next_step("ops").contains("every run logs in again");
            let actions = reason.next_actions("ops");
            assert_eq!(
                actions.contains(&"kurama login ops".to_owned()),
                kept_after,
                "{reason}: {actions:?}"
            );
            assert!(!actions.is_empty(), "{reason}");
        }
        assert_eq!(
            NotKept::NotOptedIn.next_actions("ops"),
            ["export KURAMA_SECRET_SERVICE=1", "kurama login ops"]
        );
    }

    /// `login` stops a script (`kurama login x && batch`) only for a store
    /// the person asked for, and `logout` only where something may remain.
    #[test]
    fn a_reason_is_a_failure_only_of_a_store_that_was_asked_for() {
        let failures = REASONS.map(NotKept::is_failure);
        assert_eq!(failures, [false, false, false, true, true, true, true]);
        let hidden = REASONS.map(NotKept::may_hide_entries);
        assert_eq!(hidden, [false, false, true, true, true, true, true]);
    }
}
