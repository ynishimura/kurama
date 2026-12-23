//! `NotKept`: why a run keeps no MFA session and no token for the next one, and what changes that.

/// The credential store decides it; `login`, `status`, the home screen and
/// the hints ask it for the words. `Display` is the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotKept {
    #[error("kurama uses the Linux desktop keyring only with KURAMA_SECRET_SERVICE=1")]
    NotOptedIn,
    /// Nobody could have unlocked the desktop keyring for this run, or it is
    /// not this run's to use; the text is what was found to say so.
    #[error("{0}; kurama keeps logins only from a terminal on a Linux desktop, in its keyring")]
    OutOfReach(&'static str),
    #[error("{0} is missing")]
    ToolMissing(&'static str),
    /// None runs, it is locked, or nobody unlocked it in time: `secret-tool`
    /// answers all of these with the same exit code.
    #[error("no unlocked Linux desktop keyring (Secret Service) answers")]
    NoUnlockedKeyring,
}

impl NotKept {
    /// Stable identifier for JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotOptedIn => "not_opted_in",
            Self::OutOfReach(_) => "keyring_out_of_reach",
            Self::ToolMissing(_) => "tool_missing",
            Self::NoUnlockedKeyring => "no_unlocked_keyring",
        }
    }

    /// Whether the person asked for a store that then failed. Without that,
    /// keeping nothing is how the run is meant to be.
    pub fn is_failure(self) -> bool {
        match self {
            Self::NotOptedIn | Self::OutOfReach(_) => false,
            Self::ToolMissing(_) | Self::NoUnlockedKeyring => true,
        }
    }

    /// What to do about it.
    pub fn next_step(self) -> &'static str {
        match self {
            Self::NotOptedIn => {
                "install libsecret-tools, unlock the Linux desktop keyring (Secret Service), export KURAMA_SECRET_SERVICE=1 and retry"
            }
            Self::OutOfReach(_) => {
                "run the command you need: in a terminal, it logs in by itself and asks for the code or the sign-in"
            }
            Self::ToolMissing(_) => "install libsecret-tools and GNU coreutils and retry",
            Self::NoUnlockedKeyring => {
                "start a keyring service such as gnome-keyring, unlock it and retry"
            }
        }
    }

    /// The commands after which a run finds the login of the source `name`,
    /// for an agent to hand to a person; none where no run ever does.
    pub fn next_actions(self, name: &str) -> Vec<String> {
        let login = format!("kurama login {name}");
        match self {
            Self::NotOptedIn => vec!["export KURAMA_SECRET_SERVICE=1".into(), login],
            Self::ToolMissing(_) | Self::NoUnlockedKeyring => vec![login],
            Self::OutOfReach(_) => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REASONS: [NotKept; 4] = [
        NotKept::NotOptedIn,
        NotKept::OutOfReach("SSH_CONNECTION is set"),
        NotKept::ToolMissing("/usr/bin/secret-tool"),
        NotKept::NoUnlockedKeyring,
    ];

    /// Each is one line, and none names the macOS keychain: that store is
    /// always there.
    #[test]
    fn every_reason_has_its_own_words() {
        let texts: std::collections::BTreeSet<String> =
            REASONS.iter().map(ToString::to_string).collect();
        assert_eq!(texts.len(), REASONS.len());
        for reason in REASONS {
            for text in [&reason.to_string(), reason.next_step()] {
                assert!(!text.contains('\n') && !text.contains("keychain"), "{text}");
            }
        }
    }

    /// A login is offered where the run after it finds what it got; where it
    /// does not, the person would be sent to the same answer again.
    #[test]
    fn a_login_is_a_next_action_only_where_it_is_kept() {
        let actions = REASONS.map(|reason| reason.next_actions("ops"));
        let login = "kurama login ops";
        assert_eq!(
            actions,
            [
                vec!["export KURAMA_SECRET_SERVICE=1", login],
                vec![],
                vec![login],
                vec![login]
            ]
        );
    }

    /// `login` stops a script (`kurama login x && batch`) only for a store
    /// the person asked for, and `logout` says "nothing was cleared" for the
    /// others.
    #[test]
    fn a_reason_is_a_failure_only_of_a_store_that_was_asked_for() {
        assert_eq!(REASONS.map(NotKept::is_failure), [false, false, true, true]);
    }
}
