//! What a person reads when kurama keeps no session or token between two runs: why, and the one step that changes it.

use tracing::{debug, warn};

use crate::console::progress;
use crate::domain::types::NotKept;

/// Why nothing is kept, as it is said of this run.
pub fn describe_not_kept(reason: NotKept) -> &'static str {
    match reason {
        NotKept::Disabled => "[aws.session_cache] enabled = false",
        NotKept::NotOptedIn => "KURAMA_SECRET_SERVICE is not 1",
        NotKept::NoDesktopSession => {
            "this run has no desktop session: it is over SSH, an agent's, or without a terminal on stdin"
        }
        NotKept::SecretToolMissing => "/usr/bin/secret-tool or /usr/bin/timeout is missing",
        NotKept::KeyringRefused => {
            "the Linux desktop keyring (Secret Service) is locked or did not answer"
        }
    }
}

/// What to do for the next run to find a session or token.
pub fn next_step(reason: NotKept) -> &'static str {
    match reason {
        NotKept::Disabled => "set [aws.session_cache] enabled = true, then run this again",
        NotKept::NotOptedIn => {
            "install libsecret-tools, unlock the Linux desktop keyring (Secret Service), export KURAMA_SECRET_SERVICE=1, then run this again"
        }
        NotKept::NoDesktopSession => {
            "every run logs in again here; only a terminal of a Linux desktop session reaches the desktop keyring (Secret Service)"
        }
        NotKept::SecretToolMissing => {
            "install libsecret-tools and GNU coreutils, then run this again"
        }
        NotKept::KeyringRefused => {
            "unlock the Linux desktop keyring (Secret Service), then run this again"
        }
    }
}

/// Tell the person at `kurama login` or `kurama status` that `what` is not
/// kept.
pub fn report_not_kept(what: &str, reason: NotKept) {
    progress!("# {what} ({})", describe_not_kept(reason));
    progress!("# Next: {}", next_step(reason));
}

/// A run that needed a session or token and could not keep the one it got
/// goes on with it. That is news only to a person who asked for a keyring
/// that then failed.
pub fn log_not_kept(what: &str, reason: NotKept) {
    let because = describe_not_kept(reason);
    match reason {
        NotKept::SecretToolMissing | NotKept::KeyringRefused => {
            warn!(
                "{what} is used for this run only: {because}; {}",
                next_step(reason)
            );
        }
        NotKept::Disabled | NotKept::NotOptedIn | NotKept::NoDesktopSession => {
            debug!("{what} is used for this run only: {because}");
        }
    }
}

/// The hint of an operation the credential store failed, on `os`
/// (`std::env::consts::OS`): the store has another name on each.
pub fn hint_store_failure(not_kept: Option<NotKept>, os: &str) -> String {
    if let Some(reason) = not_kept {
        return next_step(reason).to_owned();
    }
    let keyring = match os {
        "linux" => "Linux desktop keyring (Secret Service)",
        _ => "login keychain",
    };
    format!("unlock the {keyring}, or run `kurama logout --all` and retry")
}

/// The hint of a run that needs a login nobody was there for. Where nothing
/// is kept, that run would not find what `kurama login` got.
pub fn hint_login(profile: &str, not_kept: Option<NotKept>) -> String {
    match not_kept {
        None => format!("run `kurama login {profile}` in a terminal"),
        Some(reason) => format!(
            "a person runs this command itself in a terminal; `kurama login {profile}` keeps no token for it ({})",
            describe_not_kept(reason)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn the_store_is_named_as_the_system_names_it() {
        assert_eq!(
            hint_store_failure(None, "macos"),
            "unlock the login keychain, or run `kurama logout --all` and retry"
        );
        assert_eq!(
            hint_store_failure(None, "linux"),
            "unlock the Linux desktop keyring (Secret Service), or run `kurama logout --all` and retry"
        );
        assert_eq!(
            hint_store_failure(Some(NotKept::SecretToolMissing), "linux"),
            next_step(NotKept::SecretToolMissing)
        );
    }

    /// Following `run kurama login` there would fail with the same hint.
    #[test]
    fn a_login_is_the_hint_only_where_its_token_is_kept() {
        assert_eq!(
            hint_login("github", None),
            "run `kurama login github` in a terminal"
        );
        for reason in NotKept::VARIANTS {
            let hint = hint_login("github", Some(*reason));
            assert!(!hint.contains("run `kurama login"), "{hint}");
            assert!(hint.contains(describe_not_kept(*reason)), "{hint}");
        }
    }

    /// Each reason is told from the others, on one line, and none names the
    /// macOS keychain: that store is always there.
    #[test]
    fn every_reason_has_its_own_words_and_none_names_the_macos_keychain() {
        let texts: std::collections::BTreeSet<&str> = NotKept::VARIANTS
            .iter()
            .flat_map(|reason| [describe_not_kept(*reason), next_step(*reason)])
            .collect();
        assert_eq!(texts.len(), NotKept::VARIANTS.len() * 2);
        for text in texts {
            assert!(!text.contains('\n') && !text.contains("keychain"), "{text}");
        }
    }

    /// On a server there is no keyring to install or unlock.
    #[test]
    fn a_run_without_a_desktop_is_told_that_every_run_logs_in() {
        let step = next_step(NotKept::NoDesktopSession);
        assert!(step.starts_with("every run logs in again"), "{step}");
        assert!(
            !step.contains("install") && !step.contains("export"),
            "{step}"
        );
    }
}
