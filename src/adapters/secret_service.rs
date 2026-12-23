//! The keyring of a Linux desktop (Secret Service) through `secret-tool`: whether this run may use it, one entry per `(service, key)`, and why a call failed.
//!
//! It is opt-in, and only for a run in a terminal of the desktop itself,
//! where a person can have unlocked it. Compiled on every system for its
//! tests; `credential_store` chooses it on Linux only.

use super::credential_store::Run;
use crate::domain::functions::agent_policy::{AGENT_ENV, marks_an_agent};
use crate::domain::types::NotKept;
use crate::ports::StoreError;
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const TIMEOUT: &str = "/usr/bin/timeout";
const TOOL: &str = "/usr/bin/secret-tool";

/// `secret-tool` keeps this many bytes of a value, drops the rest and exits 0.
const MAX_VALUE_BYTES: usize = 8192;

/// The session bus the keyring of this run answers on. What keeps the run
/// from any keyring is named before the opt-in, which would not help there.
pub fn find_bus(run: &Run) -> Result<String, NotKept> {
    let out_of_reach = |found| Err(NotKept::OutOfReach(found));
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
    if run.text("KURAMA_SECRET_SERVICE").as_deref() != Some("1") {
        return Err(NotKept::NotOptedIn);
    }
    let mut tools = [TOOL, TIMEOUT].into_iter();
    match tools.find(|tool| !(run.has_file)(tool)) {
        Some(tool) => Err(NotKept::ToolMissing(tool)),
        None => Ok(bus),
    }
}

enum Operation<'a> {
    /// Not `lookup`: that opens an unlock dialog for a locked entry, and then
    /// answers as if there were none, as `clear` does.
    Search,
    Store(&'a [u8]),
    Clear,
}

// Keep the payload out of argv, the environment, diagnostics and files.
// Never start a bus. Only a store into a locked keyring opens a dialog, which
// the deadline ends.
fn invoke(
    bus: &str,
    service: &str,
    key: &str,
    op: Operation<'_>,
) -> Result<Zeroizing<Vec<u8>>, StoreError> {
    let mut command = Command::new(TIMEOUT);
    command
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", bus)
        .args(["--kill-after=1s", "3s", TOOL])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match op {
        Operation::Search => command.arg("search"),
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
    let printed = Zeroizing::new(output.stdout);
    if output.status.success() && written {
        return Ok(printed);
    }
    let words = String::from_utf8_lossy(&output.stderr);
    tracing::debug!(status = %output.status, "secret-tool failed: {}", words.trim());
    Err(NotKept::NoUnlockedKeyring.into())
}

/// The value in what `search` prints of an entry, one `name = value` a line.
/// It prints nothing where there is none, and one in a locked keyring without
/// its value.
fn find_value(printed: &[u8]) -> Result<Option<&[u8]>, NotKept> {
    let mut lines = printed.split(|byte| *byte == b'\n');
    match lines.find_map(|line| line.strip_prefix(b"secret = ")) {
        Some(value) => Ok(Some(value)),
        None if printed.is_empty() => Ok(None),
        None => Err(NotKept::NoUnlockedKeyring),
    }
}

fn tool_failed(error: std::io::Error) -> StoreError {
    StoreError::Backend(format!("cannot run {TOOL}: {error}"))
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, StoreError> {
    serde_json::from_slice(bytes).map_err(|_| StoreError::InvalidData)
}

pub fn load_json<T: DeserializeOwned>(
    bus: &str,
    service: &str,
    key: &str,
) -> Result<Option<T>, StoreError> {
    let printed = invoke(bus, service, key, Operation::Search)?;
    find_value(&printed)?.map(decode).transpose()
}

pub fn store_json<T: Serialize>(
    bus: &str,
    service: &str,
    key: &str,
    value: &T,
) -> Result<(), StoreError> {
    let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| StoreError::InvalidData)?);
    if json.len() > MAX_VALUE_BYTES {
        return Err(StoreError::TooLong(MAX_VALUE_BYTES));
    }
    invoke(bus, service, key, Operation::Store(&json)).map(|_| ())
}

pub fn remove(bus: &str, service: &str, key: &str) -> Result<(), StoreError> {
    let printed = invoke(bus, service, key, Operation::Search)?;
    if find_value(&printed)?.is_some() {
        invoke(bus, service, key, Operation::Clear)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As libsecret 0.20.5 and 0.21.4 print them.
    #[test]
    fn a_locked_entry_is_not_an_absent_one() {
        let open = b"[/1]\nlabel = L\nsecret = {\"a\":\"b = c\"}\ncreated = 2026-12-23 18:05:00\n";
        assert_eq!(find_value(open), Ok(Some(&b"{\"a\":\"b = c\"}"[..])));
        assert_eq!(find_value(b""), Ok(None));
        let locked = b"[/1]\nlabel = L\ncreated = 2026-12-23 18:05:00\n";
        assert_eq!(find_value(locked), Err(NotKept::NoUnlockedKeyring));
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
        let too_long = Err(StoreError::TooLong(MAX_VALUE_BYTES));
        assert_eq!(store(MAX_VALUE_BYTES - 1), too_long);
        assert_ne!(store(MAX_VALUE_BYTES - 2), too_long);
    }

    #[test]
    fn secret_service_does_not_echo_corrupt_data() {
        let err = decode::<String>(b"dummy-token").unwrap_err();
        assert_eq!(err, StoreError::InvalidData);
    }

    /// `dbus-run-session` with an unlocked gnome-keyring
    /// (`docs/development/flows/cli.md`), which it leaves locked.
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
        lock_the_keyring(bus);
        let locked = StoreError::NotKept(NotKept::NoUnlockedKeyring);
        assert_eq!(load_json::<String>(bus, token, &id), Err(locked.clone()));
        assert_eq!(store_json(bus, token, &id, &"new"), Err(locked.clone()));
        assert_eq!(remove(bus, token, &id), Err(locked));
        // What was never there is still simply absent.
        assert_eq!(load_json::<String>(bus, session, &id), Ok(None));
        assert_eq!(remove(bus, session, &id), Ok(()));
    }

    fn lock_the_keyring(bus: &str) {
        let locked = Command::new("/usr/bin/dbus-send")
            .env("DBUS_SESSION_BUS_ADDRESS", bus)
            .args([
                "--session",
                "--print-reply",
                "--dest=org.freedesktop.secrets",
                "/org/freedesktop/secrets",
                "org.freedesktop.Secret.Service.Lock",
                "array:objpath:/org/freedesktop/secrets/aliases/default",
            ])
            .stdout(Stdio::null())
            .status();
        assert!(locked.unwrap().success());
    }
}
