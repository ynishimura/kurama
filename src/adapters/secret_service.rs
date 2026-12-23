//! The keyring of a Linux desktop (Secret Service) through `secret-tool`: whether this run may use it, one entry per `(service, key)`, and why a call failed.
//!
//! It is opt-in, and only for a run in a terminal of the desktop itself,
//! where a person can have unlocked it. Compiled on every system for its
//! tests; `credential_store` chooses it on Linux only.

use super::credential_store::Run;
use super::keychain::KeychainError;
use crate::domain::functions::agent_policy::{AGENT_ENV, marks_an_agent};
use crate::domain::types::NotKept;
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const TIMEOUT: &str = "/usr/bin/timeout";
const TOOL: &str = "/usr/bin/secret-tool";

/// `secret-tool` reads this many bytes of a value, drops the rest and exits 0.
const MAX_VALUE_BYTES: usize = 8192;

/// The session bus the keyring of this run answers on. What keeps the run
/// from any keyring is named before the opt-in, which would not help there.
pub fn find_bus(run: &Run) -> Result<String, NotKept> {
    let opted_in = run.text("KURAMA_SECRET_SERVICE").as_deref() == Some("1");
    let out_of_reach = |found| Err(NotKept::OutOfReach { found, opted_in });
    if marks_an_agent((run.var)(AGENT_ENV).as_deref()) {
        return out_of_reach("KURAMA_AGENT is set");
    }
    if run.text("SSH_CONNECTION").is_some() {
        return out_of_reach("SSH_CONNECTION is set");
    }
    if !run.stdin_is_a_terminal {
        return out_of_reach("stdin is not a terminal");
    }
    let display = run.text("DISPLAY").or(run.text("WAYLAND_DISPLAY"));
    if display.is_none() {
        return out_of_reach("neither DISPLAY nor WAYLAND_DISPLAY is set");
    }
    let bus = run.text("DBUS_SESSION_BUS_ADDRESS");
    let Some(bus) = bus.filter(|address| address.starts_with("unix:") && !address.contains(';'))
    else {
        return out_of_reach("DBUS_SESSION_BUS_ADDRESS names no local bus");
    };
    if !opted_in {
        return Err(NotKept::NotOptedIn);
    }
    let mut tools = [TOOL, TIMEOUT].into_iter();
    match tools.find(|tool| !(run.has_file)(tool)) {
        Some(tool) => Err(NotKept::ToolMissing(tool)),
        None => Ok(bus),
    }
}

/// Why `secret-tool` failed, from what it printed: no service took the
/// request, or the one that did refused it. It runs without a locale, so
/// the words are always these.
pub(super) fn explain_failure(stderr: &[u8]) -> NotKept {
    let text = String::from_utf8_lossy(stderr);
    let nobody_answers = [
        "was not provided by any .service files",
        "is not activatable",
        "Could not connect",
    ];
    if nobody_answers.iter().any(|words| text.contains(words)) {
        NotKept::NoKeyringService
    } else {
        NotKept::KeyringRefused
    }
}

enum Operation<'a> {
    Lookup,
    Store(&'a [u8]),
    Clear,
}

// Keep the payload out of argv, the environment, diagnostics and files.
// Never start a bus or wait for a graphical unlock dialog.
fn invoke(
    bus: &str,
    service: &str,
    key: &str,
    op: Operation<'_>,
) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
    let mut command = Command::new(TIMEOUT);
    command
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", bus)
        .args(["--kill-after=1s", "3s", TOOL])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match op {
        Operation::Lookup => command.arg("lookup"),
        Operation::Clear => command.arg("clear"),
        Operation::Store(_) => command
            .args(["store", "--label=Kurama credentials"])
            .stdin(Stdio::piped()),
    };
    let mut child = command
        .args([
            "--",
            "application",
            "kurama",
            "service",
            service,
            "account",
            key,
        ])
        .spawn()
        .map_err(tool_failed)?;
    let written = if let Operation::Store(bytes) = op {
        child
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(bytes).is_ok())
    } else {
        true
    };
    let output = child.wait_with_output().map_err(tool_failed)?;
    let value = Zeroizing::new(output.stdout);
    let diagnostic = Zeroizing::new(output.stderr);
    match output.status.code() {
        Some(0) if written => Ok(Some(value)),
        // libsecret reports no matching item with code 1 and no diagnostic.
        Some(1) if !matches!(op, Operation::Store(_)) && diagnostic.is_empty() => Ok(None),
        _ => Err(explain_failure(&diagnostic).into()),
    }
}

fn tool_failed(error: std::io::Error) -> KeychainError {
    KeychainError::Backend(format!("cannot run {TOOL}: {error}"))
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, KeychainError> {
    serde_json::from_slice(bytes).map_err(|_| KeychainError::InvalidData)
}

pub fn load_json<T: DeserializeOwned>(
    bus: &str,
    service: &str,
    key: &str,
) -> Result<Option<T>, KeychainError> {
    invoke(bus, service, key, Operation::Lookup)?
        .map(|bytes| decode(&bytes))
        .transpose()
}

pub fn store_json<T: Serialize>(
    bus: &str,
    service: &str,
    key: &str,
    value: &T,
) -> Result<(), KeychainError> {
    let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| KeychainError::InvalidData)?);
    if json.len() > MAX_VALUE_BYTES {
        return Err(NotKept::TooLong(MAX_VALUE_BYTES).into());
    }
    invoke(bus, service, key, Operation::Store(&json)).map(|_| ())
}

pub fn remove(bus: &str, service: &str, key: &str) -> Result<(), KeychainError> {
    invoke(bus, service, key, Operation::Clear).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What libsecret and the two bus daemons print, and what a locked
    /// collection does.
    #[test]
    fn a_keyring_that_is_not_there_is_not_a_locked_one() {
        for nobody in [
            "secret-tool: The name org.freedesktop.secrets was not provided by any .service files\n",
            "secret-tool: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable\n",
            "secret-tool: Could not connect: No such file or directory\n",
        ] {
            assert_eq!(
                explain_failure(nobody.as_bytes()),
                NotKept::NoKeyringService
            );
        }
        // Refused, and killed by the timeout without a word.
        for refused in [
            "secret-tool: Cannot create an item in a locked collection\n",
            "",
        ] {
            assert_eq!(explain_failure(refused.as_bytes()), NotKept::KeyringRefused);
        }
    }

    /// The tool would keep a part of it and say nothing, and the next run
    /// could not read it.
    #[test]
    fn a_value_the_tool_would_cut_is_refused_before_it_is_started() {
        // Quotes make the JSON two bytes longer; nothing answers on this bus.
        let store = |length: usize| {
            let value = "x".repeat(length);
            store_json("unix:path=/nonexistent", "kurama-token", "x", &value)
        };
        let too_long = Err(KeychainError::NotKept(NotKept::TooLong(MAX_VALUE_BYTES)));
        assert_eq!(store(MAX_VALUE_BYTES - 1), too_long);
        assert_ne!(store(MAX_VALUE_BYTES - 2), too_long);
    }

    #[test]
    fn secret_service_does_not_echo_corrupt_data() {
        let err = decode::<String>(b"dummy-token").unwrap_err();
        assert_eq!(err, KeychainError::InvalidData);
    }

    #[test]
    #[ignore = "requires a disposable unlocked Secret Service on a private session bus"]
    fn secret_service_round_trip() {
        let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        let bus = bus.as_str();
        let id = format!("test-{}", std::process::id());
        let session = "kurama-test-session";
        let token = "kurama-test-token";
        assert_eq!(load_json::<String>(bus, session, &id).unwrap(), None);
        store_json(bus, session, &id, &"first").unwrap();
        store_json(bus, token, &id, &"other").unwrap();
        store_json(bus, session, &id, &"replacement").unwrap();
        assert_eq!(
            load_json::<String>(bus, session, &id).unwrap().as_deref(),
            Some("replacement")
        );
        remove(bus, session, &id).unwrap();
        remove(bus, session, &id).unwrap();
        assert_eq!(load_json::<String>(bus, session, &id).unwrap(), None);
        assert_eq!(
            load_json::<String>(bus, token, &id).unwrap().as_deref(),
            Some("other")
        );
        remove(bus, token, &id).unwrap();
    }
}
