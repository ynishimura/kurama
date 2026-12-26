//! Test-only store in JSON files, one per service, in place of the one a run would choose.
//!
//! Runtime scenarios use it to see that a second process reuses a session or
//! a token without touching the login keychain. Callers serialize access with
//! the profile lock, so read-modify-write is safe across processes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::{Run, Store, decide_store};
use crate::adapters::keychain::{Dialogs, ask_the_fake_person, fake_denial};
use crate::domain::types::NotKept;
use crate::ports::StoreError;

pub struct FileStore {
    pub stands_for: Box<Store>,
    /// `fails` or `fails-to-read` where `secret-tool` does, and `full` where
    /// the kernel has no room.
    state: Option<String>,
}

/// The store of a run with `KURAMA_TEST_SESSION_CACHE_FILE` or
/// `KURAMA_TEST_TOKEN_STORE_FILE`. It stands for the keychain, or with
/// `KURAMA_TEST_LINUX_STORE` for what a Linux machine with a terminal on
/// stdin would choose, where it `works`, is `missing` (no `secret-tool`, or a
/// kernel that refuses), `fails`, `fails-to-read` (the keyring was unlocked
/// too late for that) or is `full`.
#[cfg(feature = "test-fakes")]
pub fn choose_fake() -> Option<Result<Store, NotKept>> {
    [
        "KURAMA_TEST_SESSION_CACHE_FILE",
        "KURAMA_TEST_TOKEN_STORE_FILE",
    ]
    .iter()
    .find_map(std::env::var_os)?;
    let state = std::env::var("KURAMA_TEST_LINUX_STORE").ok();
    let stands_for = decide_store(&Run {
        os: if state.is_some() { "linux" } else { "macos" },
        stdin_is_a_terminal: true,
        var: &|name| std::env::var_os(name),
        has_file: &|_| state.as_deref() != Some("missing"),
        open_kernel_keyring: &|| match state.as_deref() {
            Some("missing") => Err(NotKept::KernelRefused),
            Some("full") => Err(NotKept::KernelKeyringFull),
            _ => Ok(()),
        },
    });
    Some(stands_for.map(|store| {
        Store::File(FileStore {
            stands_for: Box::new(store),
            state,
        })
    }))
}

impl FileStore {
    #[cfg(feature = "test-fakes")]
    fn path(service: &str) -> Result<PathBuf, StoreError> {
        let path = match service {
            "kurama-session" => std::env::var_os("KURAMA_TEST_SESSION_CACHE_FILE"),
            "kurama-secret" => std::env::var_os("KURAMA_TEST_PASTED_KEYS_FILE"),
            _ => std::env::var_os("KURAMA_TEST_TOKEN_STORE_FILE"),
        };
        path.map(PathBuf::from)
            .ok_or_else(|| StoreError::Backend(format!("no test file stands for {service}")))
    }

    fn read(&self, service: &str) -> Result<BTreeMap<String, Value>, StoreError> {
        if self.state.as_deref() == Some("fails") {
            return Err(NotKept::NoUnlockedKeyring.into());
        }
        match std::fs::read_to_string(Self::path(service)?) {
            Ok(content) => serde_json::from_str(&content).map_err(|_| StoreError::InvalidData),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(StoreError::Backend(error.to_string())),
        }
    }

    fn write(&self, service: &str, entries: &BTreeMap<String, Value>) -> Result<(), StoreError> {
        let content = serde_json::to_string(entries).map_err(|_| StoreError::InvalidData)?;
        std::fs::write(Self::path(service)?, content)
            .map_err(|error| StoreError::Backend(error.to_string()))
    }

    pub fn load_json<T: DeserializeOwned>(
        &self,
        service: &str,
        key: &str,
        dialogs: Dialogs,
    ) -> Result<Option<T>, StoreError> {
        if let Some(denied) = fake_denial() {
            return Err(StoreError::Denied(denied));
        }
        if self.state.as_deref() == Some("fails-to-read") {
            return Err(NotKept::NoUnlockedKeyring.into());
        }
        let Some(entry) = self.read(service)?.remove(key) else {
            return Ok(None);
        };
        ask_the_fake_person(service, key, dialogs)?;
        serde_json::from_value(entry).map_err(|_| StoreError::InvalidData)
    }

    pub fn store_json<T: Serialize>(
        &self,
        service: &str,
        key: &str,
        value: &T,
    ) -> Result<(), StoreError> {
        if self.state.as_deref() == Some("full") {
            return Err(NotKept::KernelKeyringFull.into());
        }
        let value = serde_json::to_value(value).map_err(|_| StoreError::InvalidData)?;
        let mut entries = self.read(service)?;
        entries.insert(key.to_owned(), value);
        self.write(service, &entries)
    }

    pub fn remove(&self, service: &str, key: &str) -> Result<(), StoreError> {
        let mut entries = self.read(service)?;
        entries.remove(key);
        self.write(service, &entries)
    }
}
