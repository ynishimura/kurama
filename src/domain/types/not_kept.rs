//! `NotKept`: why a run keeps no MFA session and no token for the next one, and what changes that.

/// The credential store decides it; `login`, `status`, the home screen and
/// the hints ask it for the words. `Display` is the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotKept {
    #[error("kurama uses the Linux desktop keyring only with KURAMA_SESSION_STORE=secret-service")]
    NotOptedIn,
    /// Nobody could have unlocked the desktop keyring for this run, or it is
    /// not this run's to use; the text is what was found to say so.
    #[error("{0}; the Linux desktop keyring is only for a terminal on the desktop")]
    OutOfReach(&'static str),
    #[error("{0} is missing")]
    ToolMissing(&'static str),
    /// None runs, it is locked, or nobody unlocked it in time: `secret-tool`
    /// answers all of these with the same exit code.
    #[error("no unlocked Linux desktop keyring (Secret Service) answers")]
    NoUnlockedKeyring,
    #[error(
        "the kernel refuses its keyring, as in a container with Docker's default seccomp profile"
    )]
    KernelRefused,
    #[error("the kernel keyring of this user is full (kernel.keys.maxbytes, kernel.keys.maxkeys)")]
    KernelKeyringFull,
    /// The one reason that ends the run, as a usage error.
    #[error("KURAMA_SESSION_STORE is neither `kernel` nor `secret-service`")]
    UnknownStore,
}

impl NotKept {
    /// Stable identifier for JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotOptedIn => "not_opted_in",
            Self::OutOfReach(_) => "keyring_out_of_reach",
            Self::ToolMissing(_) => "tool_missing",
            Self::NoUnlockedKeyring => "no_unlocked_keyring",
            Self::KernelRefused => "kernel_keyring_refused",
            Self::KernelKeyringFull => "kernel_keyring_full",
            Self::UnknownStore => "unknown_store",
        }
    }

    /// Whether the person asked for a store that then failed. Without that,
    /// keeping nothing is how the run is meant to be.
    pub fn is_failure(self) -> bool {
        match self {
            Self::NotOptedIn | Self::OutOfReach(_) => false,
            Self::ToolMissing(_)
            | Self::NoUnlockedKeyring
            | Self::KernelRefused
            | Self::KernelKeyringFull
            | Self::UnknownStore => true,
        }
    }

    /// What to do about it, for the login of the source `name`: what a shell
    /// reads as its name, or `<profile>`.
    pub fn next_step(self, name: &str) -> String {
        let text = match self {
            Self::NotOptedIn => {
                "install libsecret-tools, unlock the Linux desktop keyring (Secret Service), export KURAMA_SESSION_STORE=secret-service and retry"
            }
            Self::OutOfReach(_) => {
                return format!(
                    "export KURAMA_SESSION_STORE=kernel and run `kurama login {name}`: the kernel keeps logins until a reboot, and every program of this user can read them"
                );
            }
            Self::ToolMissing(_) => "install libsecret-tools and GNU coreutils and retry",
            Self::NoUnlockedKeyring => {
                "start a keyring service such as gnome-keyring, unlock it and retry"
            }
            Self::KernelRefused => {
                "unset KURAMA_SESSION_STORE and run the command you need: in a terminal, it logs in by itself and asks for the code or the sign-in"
            }
            Self::KernelKeyringFull => {
                "run `kurama logout <profile>` for a login you do not need, or raise the sysctls kernel.keys.maxbytes and kernel.keys.maxkeys, and retry"
            }
            Self::UnknownStore => "set it to one of them, or unset it",
        };
        text.into()
    }

    /// The commands after which a run finds the login of the source `name`,
    /// for an agent to hand to a person; none where no run ever does.
    pub fn next_actions(self, name: &str) -> Vec<String> {
        let login = format!("kurama login {name}");
        match self {
            Self::NotOptedIn => vec!["export KURAMA_SESSION_STORE=secret-service".into(), login],
            Self::OutOfReach(_) => vec!["export KURAMA_SESSION_STORE=kernel".into(), login],
            Self::ToolMissing(_) | Self::NoUnlockedKeyring | Self::KernelKeyringFull => vec![login],
            Self::KernelRefused | Self::UnknownStore => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REASONS: [NotKept; 7] = [
        NotKept::NotOptedIn,
        NotKept::OutOfReach("SSH_CONNECTION is set"),
        NotKept::ToolMissing("/usr/bin/secret-tool"),
        NotKept::NoUnlockedKeyring,
        NotKept::KernelRefused,
        NotKept::KernelKeyringFull,
        NotKept::UnknownStore,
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
                // A login or a logout as written would be a usage error.
                assert!(
                    !text.contains("login`") && !text.contains("logout`"),
                    "{text}"
                );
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
                vec!["export KURAMA_SESSION_STORE=secret-service", login],
                vec!["export KURAMA_SESSION_STORE=kernel", login],
                vec![login],
                vec![login],
                vec![],
                vec![login],
                vec![]
            ]
        );
    }

    /// `login` stops a script (`kurama login x && batch`) only for a store
    /// the person asked for, and `logout` says "nothing was cleared" for the
    /// others.
    #[test]
    fn a_reason_is_a_failure_only_of_a_store_that_was_asked_for() {
        assert_eq!(
            REASONS.map(NotKept::is_failure),
            [false, false, true, true, true, true, true]
        );
    }
}
