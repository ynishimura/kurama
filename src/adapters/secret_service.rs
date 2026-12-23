//! Optional Linux Secret Service cache shared by MFA and OAuth.

use super::desktop_keyring::{explain_exit, find_session_bus, opted_in};
use super::keychain::KeychainError;
use crate::domain::types::NotKept;
use serde::{Serialize, de::DeserializeOwned};
use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

const TOOL: &str = "/usr/bin/secret-tool";

enum Operation<'a> {
    Lookup,
    Store(&'a [u8]),
    Clear,
}

// Keep the payload out of argv, the environment, diagnostics and files.
// An unlocked desktop session is optional. Never start a bus or wait for
// a graphical unlock dialog in an agent, SSH or non-terminal invocation.
fn invoke(
    service: &str,
    key: &str,
    op: Operation<'_>,
) -> Result<Option<Zeroizing<Vec<u8>>>, KeychainError> {
    let bus = find_session_bus(std::io::stdin().is_terminal()).map_err(KeychainError::NotKept)?;
    let mut command = Command::new("/usr/bin/timeout");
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
        .map_err(|_| KeychainError::NotKept(NotKept::SecretToolMissing))?;
    let written = if let Operation::Store(bytes) = op {
        child
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(bytes).is_ok())
    } else {
        true
    };
    let output = child
        .wait_with_output()
        .map_err(|_| KeychainError::NotKept(NotKept::KeyringRefused))?;
    let value = Zeroizing::new(output.stdout);
    let diagnostic = Zeroizing::new(output.stderr);
    match output.status.code() {
        Some(0) if written => Ok(Some(value)),
        // libsecret reports no matching item with code 1 and no diagnostic.
        Some(1) if !matches!(op, Operation::Store(_)) && diagnostic.is_empty() => Ok(None),
        code => Err(KeychainError::NotKept(explain_exit(code))),
    }
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, KeychainError> {
    serde_json::from_slice(bytes).map_err(|_| KeychainError::InvalidData)
}

pub fn load_json<T: DeserializeOwned>(
    service: &str,
    key: &str,
) -> Result<Option<T>, KeychainError> {
    invoke(service, key, Operation::Lookup)?
        .map(|bytes| decode(&bytes))
        .transpose()
}

pub fn store_json<T: Serialize>(service: &str, key: &str, value: &T) -> Result<(), KeychainError> {
    let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| KeychainError::InvalidData)?);
    invoke(service, key, Operation::Store(&json)).map(|_| ())
}

/// Without the opt-in kurama reaches no keyring, so there is nothing to remove.
pub fn remove(service: &str, key: &str) -> Result<(), KeychainError> {
    if !opted_in() {
        return Ok(());
    }
    invoke(service, key, Operation::Clear).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_service_does_not_echo_corrupt_data() {
        let err = decode::<String>(b"dummy-token").unwrap_err();
        assert_eq!(err, KeychainError::InvalidData);
    }

    #[test]
    #[ignore = "requires a disposable unlocked Secret Service on a private session bus"]
    fn secret_service_round_trip() {
        let id = format!("test-{}", std::process::id());
        let session = "kurama-test-session";
        let token = "kurama-test-token";
        assert_eq!(load_json::<String>(session, &id).unwrap(), None);
        store_json(session, &id, &"first").unwrap();
        store_json(token, &id, &"other").unwrap();
        store_json(session, &id, &"replacement").unwrap();
        assert_eq!(
            load_json::<String>(session, &id).unwrap().as_deref(),
            Some("replacement")
        );
        remove(session, &id).unwrap();
        remove(session, &id).unwrap();
        assert_eq!(load_json::<String>(session, &id).unwrap(), None);
        assert_eq!(
            load_json::<String>(token, &id).unwrap().as_deref(),
            Some("other")
        );
        remove(token, &id).unwrap();
    }
}
