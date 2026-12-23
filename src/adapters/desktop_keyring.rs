//! Whether a Linux run reaches the desktop keyring, and why it keeps nothing when it does not; decided from its environment and from how `secret-tool` ended.
//!
//! Compiled on every system for its tests and for the runtime scenarios, so
//! the decision is the one a Linux machine takes.

use crate::domain::types::NotKept;

/// Whether the person asked for the keyring.
pub fn opted_in() -> bool {
    std::env::var("KURAMA_SECRET_SERVICE").as_deref() == Ok("1")
}

/// The session bus the keyring of this run answers on, or why it keeps
/// nothing.
pub fn find_session_bus(stdin_is_a_terminal: bool) -> Result<String, NotKept> {
    let is_set = |name: &str| std::env::var_os(name).is_some();
    choose_bus(
        has_a_desktop(stdin_is_a_terminal, is_set),
        std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(),
        opted_in(),
    )
}

/// Whether a person sits at the desktop this run belongs to and could have
/// unlocked its keyring.
fn has_a_desktop(stdin_is_a_terminal: bool, is_set: impl Fn(&str) -> bool) -> bool {
    stdin_is_a_terminal
        && !is_set("KURAMA_AGENT")
        && !is_set("SSH_CONNECTION")
        && (is_set("DISPLAY") || is_set("WAYLAND_DISPLAY"))
}

/// A local bus of a desktop the person opted in on. Without a desktop there
/// is nothing to opt in to, so that is the reason given first.
fn choose_bus(desktop: bool, bus: Option<String>, opted_in: bool) -> Result<String, NotKept> {
    let bus = bus
        .filter(|address| desktop && address.starts_with("unix:") && !address.contains(';'))
        .ok_or(NotKept::NoDesktopSession)?;
    if opted_in {
        Ok(bus)
    } else {
        Err(NotKept::NotOptedIn)
    }
}

/// Why `secret-tool` failed, from the exit code of the timeout(1) it runs
/// under: 127 is a command that is not there.
pub fn explain_exit(code: Option<i32>) -> NotKept {
    match code {
        Some(127) => NotKept::SecretToolMissing,
        _ => NotKept::KeyringRefused,
    }
}

/// What a runtime scenario gives the file-backed stores in place of a Linux
/// machine: the decision above on the scenario's environment, as if stdin
/// were a terminal, then `KURAMA_TEST_SECRET_TOOL_EXIT` as the exit code of
/// `secret-tool`, where 0 means that the file is used.
#[cfg(feature = "test-fakes")]
pub fn fake_refusal() -> Option<NotKept> {
    let code = std::env::var("KURAMA_TEST_SECRET_TOOL_EXIT").ok()?;
    let code: i32 = code
        .parse()
        .expect("KURAMA_TEST_SECRET_TOOL_EXIT is an exit code");
    match find_session_bus(true) {
        Err(reason) => Some(reason),
        Ok(_) if code == 0 => None,
        Ok(_) => Some(explain_exit(Some(code))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL_BUS: &str = "unix:path=/run/user/1000/bus";

    fn reason(desktop: bool, bus: Option<&str>, opted_in: bool) -> Option<NotKept> {
        choose_bus(desktop, bus.map(str::to_owned), opted_in).err()
    }

    #[test]
    fn the_keyring_needs_the_opt_in_and_a_local_desktop() {
        assert_eq!(
            choose_bus(true, Some(LOCAL_BUS.into()), true).as_deref(),
            Ok(LOCAL_BUS)
        );
        let no_desktop = Some(NotKept::NoDesktopSession);
        for remote in ["tcp:host=remote", "unix:path=/a;tcp:host=remote"] {
            assert_eq!(reason(true, Some(remote), true), no_desktop, "{remote}");
        }
        assert_eq!(reason(true, None, true), no_desktop);
        assert_eq!(reason(false, Some(LOCAL_BUS), true), no_desktop);
        assert_eq!(
            reason(true, Some(LOCAL_BUS), false),
            Some(NotKept::NotOptedIn)
        );
    }

    /// Telling a person on a server to opt in would send them to a keyring
    /// that is not there.
    #[test]
    fn a_run_without_a_desktop_is_not_told_to_opt_in() {
        assert_eq!(
            reason(false, Some(LOCAL_BUS), false),
            Some(NotKept::NoDesktopSession)
        );
    }

    #[rstest::rstest]
    #[case(true, &["DISPLAY"], true)]
    #[case(true, &["WAYLAND_DISPLAY"], true)]
    #[case(true, &[], false)]
    #[case(false, &["DISPLAY"], false)]
    #[case(true, &["DISPLAY", "SSH_CONNECTION"], false)]
    #[case(true, &["DISPLAY", "KURAMA_AGENT"], false)]
    fn a_desktop_is_a_person_at_a_local_terminal(
        #[case] stdin_is_a_terminal: bool,
        #[case] set: &[&str],
        #[case] expected: bool,
    ) {
        assert_eq!(
            has_a_desktop(stdin_is_a_terminal, |name| set.contains(&name)),
            expected
        );
    }

    #[test]
    fn a_missing_secret_tool_is_not_a_locked_keyring() {
        assert_eq!(explain_exit(Some(127)), NotKept::SecretToolMissing);
        // Refused, timed out, killed.
        for code in [Some(1), Some(124), None] {
            assert_eq!(explain_exit(code), NotKept::KeyringRefused, "{code:?}");
        }
    }
}
