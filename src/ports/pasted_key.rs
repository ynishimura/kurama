//! Why a key a person pastes for an `[auth.*]` (`keychain://<name>`) is not at hand, in words a person can act on.

use super::session_cache::StoreError;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::NotKept;

/// `Display` says what is the case, and `hint` what to do about it. A key
/// that is there and cannot be read is never taken for a missing one: the
/// person would paste a new one over it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PastedKeyError {
    #[error("no key is kept for '{name}'")]
    Missing { name: String },
    #[error("{}", tell_unreadable(.name, .store, .why))]
    Unreadable {
        name: String,
        store: &'static str,
        why: StoreError,
    },
    #[error("this machine has no lasting store for the key of '{name}': {why}")]
    NoStore { name: String, why: String },
    #[error("the key of '{name}' could not be changed in the {store}: {}", tell(.why))]
    NotChanged {
        name: String,
        store: &'static str,
        why: StoreError,
    },
    /// An agent's run, or one without a terminal.
    #[error("the {noun} of '{name}' is pasted by a person at a terminal")]
    NobodyToAsk {
        noun: String,
        name: String,
        command: String,
    },
    #[error("no key was pasted, and nothing was changed")]
    NothingPasted { command: String },
}

impl PastedKeyError {
    pub fn hint(&self) -> String {
        match self {
            Self::Missing { name } => {
                format!(
                    "run `kurama login {}` in a terminal and paste it",
                    shell_quote(name)
                )
            }
            Self::Unreadable {
                name,
                why: StoreError::NotKept(reason),
                ..
            }
            | Self::NotChanged {
                name,
                why: StoreError::NotKept(reason),
                ..
            } => reason.next_step(&shell_quote(name)),
            Self::Unreadable {
                why: StoreError::Backend(_),
                ..
            }
            | Self::NotChanged { .. } => {
                "unlock the login keychain (Keychain Access shows it) and run the command again"
                    .to_owned()
            }
            Self::Unreadable { name, .. } => {
                let name = shell_quote(name);
                format!(
                    "run the command again in a terminal of your own and choose Always Allow when macOS asks, or remove the key with `kurama logout {name}` and paste it again"
                )
            }
            Self::NoStore { name, .. } => format!(
                "a key can be kept in the login keychain of macOS and, with KURAMA_SESSION_STORE=secret-service, in the keyring of a Linux desktop; elsewhere name where [auth.{name}] reads it: op://, aws-secrets:// or aws-ssm://"
            ),
            Self::NobodyToAsk { command, .. } => format!("run `{command}` in a terminal"),
            Self::NothingPasted { command } => {
                format!("copy the key where it was made and run `{command}`")
            }
        }
    }
}

fn tell_unreadable(name: &str, store: &str, why: &StoreError) -> String {
    let what = match why {
        // Whether it has one is not known either.
        StoreError::NotKept(_) | StoreError::Backend(_) => {
            format!("kurama cannot look into the {store} for the key of '{name}'")
        }
        StoreError::Denied(_) | StoreError::TooLong(_) | StoreError::InvalidData => {
            format!("the key of '{name}' is in the {store} and cannot be read")
        }
    };
    format!("{what}: {}", tell(why))
}

fn tell(why: &StoreError) -> String {
    match why {
        // Its own words are about a cache of the person who built kurama.
        StoreError::Denied(denied) => {
            format!("macOS refuses it to this kurama (error {})", denied.code)
        }
        StoreError::NotKept(reason) => NotKept::to_string(reason),
        StoreError::Backend(_) | StoreError::TooLong(_) | StoreError::InvalidData => {
            why.describe("the store", "the entry is not one kurama wrote")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::KeychainDenied;

    fn errors() -> Vec<PastedKeyError> {
        let name = || "gh".to_owned();
        let store = "login keychain";
        let command = || "kurama login gh".to_owned();
        let mut errors = vec![
            PastedKeyError::Missing { name: name() },
            PastedKeyError::NoStore {
                name: name(),
                why: "it forgets".to_owned(),
            },
            PastedKeyError::NobodyToAsk {
                noun: "token".to_owned(),
                name: name(),
                command: command(),
            },
            PastedKeyError::NothingPasted { command: command() },
        ];
        for why in [
            StoreError::Denied(KeychainDenied { code: -25293 }),
            StoreError::NotKept(NotKept::NoUnlockedKeyring),
            StoreError::Backend("busy".to_owned()),
            StoreError::TooLong(10),
            StoreError::InvalidData,
        ] {
            errors.push(PastedKeyError::Unreadable {
                name: name(),
                store,
                why: why.clone(),
            });
            errors.push(PastedKeyError::NotChanged {
                name: name(),
                store,
                why,
            });
        }
        errors
    }

    /// `logout --all` is what a broken cache is repaired with; it leaves the
    /// pasted keys, so it is never the way out here. The command has to work
    /// before config.toml has the section as well, which a login does not.
    #[test]
    fn each_error_is_one_line_with_a_step_that_helps() {
        for error in errors() {
            let hint = error.hint();
            for text in [error.to_string(), hint.clone()] {
                assert!(!text.contains('\n') && !text.is_empty(), "{text}");
                assert!(!text.contains("--all"), "{text}");
            }
        }
    }

    /// A Mac without a login keychain answers this for every name.
    #[test]
    fn a_store_that_fails_says_nothing_about_the_key() {
        let failed = PastedKeyError::Unreadable {
            name: "gh".to_owned(),
            store: "login keychain",
            why: StoreError::Backend("A default keychain could not be found.".to_owned()),
        };
        let text = failed.to_string();
        assert!(
            text.starts_with("kurama cannot look into the login keychain for the key of 'gh'"),
            "{text}"
        );
        assert!(!failed.hint().contains("logout"), "{}", failed.hint());
    }

    #[test]
    fn an_unreadable_key_is_not_a_missing_one() {
        let unreadable = PastedKeyError::Unreadable {
            name: "gh".to_owned(),
            store: "login keychain",
            why: StoreError::Denied(KeychainDenied { code: -25293 }),
        };
        let text = unreadable.to_string();
        assert!(text.contains("cannot be read"), "{text}");
        assert!(text.contains("-25293"), "{text}");
        assert!(!text.contains("no key"), "{text}");
        assert!(unreadable.hint().contains("`kurama logout gh`"));
        let locked = PastedKeyError::Unreadable {
            name: "gh".to_owned(),
            store: "Linux desktop keyring (Secret Service)",
            why: StoreError::NotKept(NotKept::NoUnlockedKeyring),
        };
        assert_eq!(
            locked.to_string(),
            "kurama cannot look into the Linux desktop keyring (Secret Service) for the key of \
             'gh': no unlocked Linux desktop keyring (Secret Service) answers"
        );
    }
}
