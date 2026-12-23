//! Test-only store in two JSON files, in place of the one a run would choose.
//!
//! Runtime scenarios use it to see that a second process reuses a session or
//! a token without touching the login keychain. Callers serialize access with
//! the profile lock, so read-modify-write is safe across processes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::{Run, Store, decide_store};
use crate::adapters::keychain::{KeychainError, fake_denial};
use crate::adapters::secret_service::explain_failure;
use crate::domain::types::NotKept;

pub struct FileStore {
    pub stands_for: Box<Store>,
    /// What `secret-tool` prints on stderr when it fails.
    tool_error: Option<String>,
}

/// The store of a run with `KURAMA_TEST_SESSION_CACHE_FILE` or
/// `KURAMA_TEST_TOKEN_STORE_FILE`. It stands for the keychain, or with
/// `KURAMA_TEST_SECRET_TOOL` for what a Linux machine with a terminal on
/// stdin would choose: `works`, `missing`, or what the tool prints when it
/// fails.
#[cfg(feature = "test-fakes")]
pub fn choose_fake() -> Option<Result<Store, NotKept>> {
    [
        "KURAMA_TEST_SESSION_CACHE_FILE",
        "KURAMA_TEST_TOKEN_STORE_FILE",
    ]
    .iter()
    .find_map(std::env::var_os)?;
    let tool = std::env::var("KURAMA_TEST_SECRET_TOOL").ok();
    let stands_for = decide_store(&Run {
        os: if tool.is_some() { "linux" } else { "macos" },
        stdin_is_a_terminal: true,
        var: &|name| std::env::var_os(name),
        has_file: &|_| tool.as_deref() != Some("missing"),
    });
    Some(stands_for.map(|store| {
        Store::File(FileStore {
            stands_for: Box::new(store),
            tool_error: tool.filter(|answer| answer != "works"),
        })
    }))
}

impl FileStore {
    #[cfg(feature = "test-fakes")]
    fn path(service: &str) -> Result<PathBuf, KeychainError> {
        let path = match service {
            "kurama-session" => std::env::var_os("KURAMA_TEST_SESSION_CACHE_FILE"),
            _ => std::env::var_os("KURAMA_TEST_TOKEN_STORE_FILE"),
        };
        path.map(PathBuf::from)
            .ok_or_else(|| KeychainError::Backend(format!("no test file stands for {service}")))
    }

    fn read(&self, service: &str) -> Result<BTreeMap<String, Value>, KeychainError> {
        if let Some(error) = &self.tool_error {
            return Err(explain_failure(error.as_bytes()).into());
        }
        match std::fs::read_to_string(Self::path(service)?) {
            Ok(content) => serde_json::from_str(&content).map_err(|_| KeychainError::InvalidData),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(error) => Err(KeychainError::Backend(error.to_string())),
        }
    }

    fn write(&self, service: &str, entries: &BTreeMap<String, Value>) -> Result<(), KeychainError> {
        let content = serde_json::to_string(entries).map_err(|_| KeychainError::InvalidData)?;
        std::fs::write(Self::path(service)?, content)
            .map_err(|error| KeychainError::Backend(error.to_string()))
    }

    pub fn load_json<T: DeserializeOwned>(
        &self,
        service: &str,
        key: &str,
    ) -> Result<Option<T>, KeychainError> {
        if let Some(denied) = fake_denial() {
            return Err(KeychainError::Denied(denied));
        }
        let entry = self.read(service)?.remove(key);
        entry
            .map(|value| serde_json::from_value(value).map_err(|_| KeychainError::InvalidData))
            .transpose()
    }

    pub fn store_json<T: Serialize>(
        &self,
        service: &str,
        key: &str,
        value: &T,
    ) -> Result<(), KeychainError> {
        let value = serde_json::to_value(value).map_err(|_| KeychainError::InvalidData)?;
        let mut entries = self.read(service)?;
        entries.insert(key.to_owned(), value);
        self.write(service, &entries)
    }

    pub fn remove(&self, service: &str, key: &str) -> Result<(), KeychainError> {
        let mut entries = self.read(service)?;
        entries.remove(key);
        self.write(service, &entries)
    }
}
