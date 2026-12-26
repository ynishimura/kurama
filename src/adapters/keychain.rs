//! One macOS keychain entry per `(service, key)` with a JSON value in the
//! password field. The session cache (service `kurama-session`), the
//! token store (`kurama-token`) and the pasted keys (`kurama-secret`) share
//! it. Headless callers, and a read for a list, get an error instead of a
//! Keychain dialog. Runtime scenarios read raw secrets from a directory instead
//! (`--features test-fakes` plus `KURAMA_TEST_KEYCHAIN_SECRET_DIR`, one file
//! per `<service>/<key>`, byte for byte as the keychain would return it).
//! Other platforms report that native keychain reads are unavailable; the
//! file-backed secret fake remains available for their runtime scenarios.

use crate::console::progress_once;
#[cfg(any(target_os = "macos", feature = "test-fakes"))]
use crate::domain::functions::agent_policy::find_agent_mark;
use crate::ports::{KeychainDenied, StoreError};
#[cfg(target_os = "macos")]
use serde::Serialize;
#[cfg(target_os = "macos")]
use serde::de::DeserializeOwned;
#[cfg(target_os = "macos")]
use std::sync::{PoisonError, RwLock};

/// Whether macOS may ask the person here before it lets this build read an
/// entry another one wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialogs {
    /// To use the entry. Nobody is asked without a terminal on stdin, nor in
    /// an agent's run.
    Allowed,
    /// To list what is there: such an entry is refused at once.
    Off,
}

#[cfg(any(target_os = "macos", feature = "test-fakes"))]
impl Dialogs {
    fn or_off_without_a_person(self) -> Self {
        let is_an_agents = find_agent_mark(|name| std::env::var_os(name)).is_some();
        if is_an_agents || !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            Self::Off
        } else {
            self
        }
    }
}

#[cfg(target_os = "macos")]
pub fn load_json<T: DeserializeOwned>(
    service: &str,
    key: &str,
    dialogs: Dialogs,
) -> Result<Option<T>, StoreError> {
    with_entry(service, key, dialogs, |entry| {
        decode_found(entry.password())
    })
}

/// The password field as it was stored, for an entry whose value is not JSON
/// (a 1Password service account token added with `security add-generic-password`).
pub fn load_secret(
    service: &str,
    key: &str,
    dialogs: Dialogs,
) -> Result<Option<zeroize::Zeroizing<String>>, StoreError> {
    #[cfg(feature = "test-fakes")]
    if let Some(dir) = std::env::var_os("KURAMA_TEST_KEYCHAIN_SECRET_DIR") {
        // Both dimensions, and no trimming: the keychain returns what was
        // stored, so a scenario must be able to see a stray newline too.
        let entry = std::path::Path::new(&dir).join(service).join(key);
        return match std::fs::read_to_string(entry) {
            Ok(_) if let Some(denied) = fake_denial() => Err(StoreError::Denied(denied)),
            Ok(value) => {
                ask_the_fake_person(service, key, dialogs)?;
                Ok(Some(zeroize::Zeroizing::new(value)))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Backend(error.to_string())),
        };
    }
    #[cfg(target_os = "macos")]
    {
        with_entry(service, key, dialogs, |entry| read_text(entry.password()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (service, key, dialogs);
        Err(StoreError::Backend(
            "the keychain is only available on macOS; export OP_SERVICE_ACCOUNT_TOKEN instead"
                .into(),
        ))
    }
}

/// A password as it is given, for the test that plants a value `store_json`
/// would never write.
#[cfg(all(test, target_os = "macos"))]
pub fn store_text(service: &str, key: &str, text: &str) -> Result<(), StoreError> {
    with_entry(service, key, Dialogs::Allowed, |entry| {
        entry.set_password(text).map_err(backend_error)
    })
}

/// An entry this build may not write is replaced rather than kept: a session
/// and a token are caches, and one that can be neither read nor overwritten
/// would stay poisoned for every later run. A pasted key is no cache, and it
/// is only written with the one a person just gave to replace it. macOS answers such a write with
/// `errSecDuplicateItem` (the entry exists and this signature is not on its
/// access list) or with the access-denied codes, and deleting it needs no
/// grant, so a second attempt writes an entry this build owns.
#[cfg(target_os = "macos")]
const DUPLICATE_ITEM: i32 = -25299;

/// `errSecItemNotFound`: there is no such entry.
#[cfg(target_os = "macos")]
const ITEM_NOT_FOUND: i32 = -25300;

/// What Keychain Services answers: a value or a macOS status code.
#[cfg(target_os = "macos")]
type Status<T> = Result<T, security_framework::base::Error>;

/// One generic password of the login keychain, named by service and account.
#[cfg(target_os = "macos")]
struct Entry<'a> {
    keychain: security_framework::os::macos::keychain::SecKeychain,
    service: &'a str,
    key: &'a str,
}

#[cfg(target_os = "macos")]
impl Entry<'_> {
    fn password(&self) -> Status<zeroize::Zeroizing<Vec<u8>>> {
        let (password, _item) = self
            .keychain
            .find_generic_password(self.service, self.key)?;
        Ok(zeroize::Zeroizing::new(password.to_vec()))
    }

    /// Write the password field, creating the entry when it is absent.
    fn set_password(&self, password: &str) -> Status<()> {
        self.keychain
            .set_generic_password(self.service, self.key, password.as_bytes())
    }

    fn delete(&self) -> Status<()> {
        security_framework::item::ItemSearchOptions::new()
            .keychains(std::slice::from_ref(&self.keychain))
            .class(security_framework::item::ItemClass::generic_password())
            .service(self.service)
            .account(self.key)
            .delete()
    }
}

#[cfg(target_os = "macos")]
pub fn store_json<T: Serialize>(service: &str, key: &str, value: &T) -> Result<(), StoreError> {
    let json =
        zeroize::Zeroizing::new(serde_json::to_string(value).map_err(|_| StoreError::InvalidData)?);
    with_entry(service, key, Dialogs::Allowed, |entry| {
        write_replacing(|| entry.set_password(&json), || entry.delete())
    })
}

/// Write an entry through `set`, and when the write says the entry is out of
/// reach, `delete` it and `set` once more. The retry's own failure is the one
/// worth reporting, since the first said only "it exists".
#[cfg(target_os = "macos")]
fn write_replacing(
    set: impl Fn() -> Status<()>,
    delete: impl FnOnce() -> Status<()>,
) -> Result<(), StoreError> {
    match set() {
        Ok(()) => Ok(()),
        Err(error) if replaces_the_entry(&error) => {
            delete().map_err(backend_error)?;
            set().map_err(backend_error)
        }
        Err(error) => Err(backend_error(error)),
    }
}

/// Whether a failed write means the entry is there but out of reach, which
/// deleting it fixes.
#[cfg(target_os = "macos")]
fn replaces_the_entry(error: &security_framework::base::Error) -> bool {
    error.code() == DUPLICATE_ITEM || ACCESS_DENIED_CODES.contains(&error.code())
}

/// Removing an absent entry is not an error.
#[cfg(target_os = "macos")]
pub fn remove(service: &str, key: &str) -> Result<(), StoreError> {
    with_entry(service, key, Dialogs::Allowed, |entry| {
        accept_missing(entry.delete())
    })
}

#[cfg(target_os = "macos")]
fn accept_missing(deleted: Status<()>) -> Result<(), StoreError> {
    match deleted {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(()),
        Err(error) => Err(backend_error(error)),
    }
}

/// macOS grants keychain access per binary signature, and every build is
/// ad-hoc signed with a new hash, so a rebuilt kurama is not on an existing
/// entry's access list. Reading it then fails with `errSecAuthFailed` (the
/// grant is missing or someone denied the dialog) or
/// `errSecInteractionNotAllowed` (the dialog that would grant it was off, as
/// `Dialogs` says, or the keychain is locked). macOS words the first
/// one as a wrong password, which it is not: both mean the same thing to a
/// caller, and both are fixed the same way.
#[cfg(target_os = "macos")]
const ACCESS_DENIED_CODES: [i32; 2] = [-25293, -25308];

#[cfg(target_os = "macos")]
fn backend_error(error: security_framework::base::Error) -> StoreError {
    let code = error.code();
    if ACCESS_DENIED_CODES.contains(&code) {
        return StoreError::Denied(KeychainDenied { code });
    }
    StoreError::Backend(error.to_string())
}

/// The denial a runtime scenario asks the file-backed stores to answer with
/// (`KURAMA_TEST_KEYCHAIN_DENIED=<status code>`), as a rebuilt kurama is
/// answered by the real keychain.
#[cfg(feature = "test-fakes")]
pub fn fake_denial() -> Option<KeychainDenied> {
    let code = std::env::var("KURAMA_TEST_KEYCHAIN_DENIED").ok()?;
    Some(KeychainDenied {
        code: code
            .parse()
            .expect("KURAMA_TEST_KEYCHAIN_DENIED is a status code"),
    })
}

/// What a rebuilt kurama is answered for an entry that is there
/// (`KURAMA_TEST_KEYCHAIN_DIALOGS=<file>`): a run that may ask opens a dialog,
/// which the file names, and the person there chooses Always Allow.
#[cfg(feature = "test-fakes")]
pub fn ask_the_fake_person(service: &str, key: &str, dialogs: Dialogs) -> Result<(), StoreError> {
    let Some(file) = std::env::var_os("KURAMA_TEST_KEYCHAIN_DIALOGS") else {
        return Ok(());
    };
    let entry = format!("{service}/{key}");
    let mut allowed = std::fs::read_to_string(&file).unwrap_or_default();
    if allowed.lines().any(|line| line == entry) {
        return Ok(());
    }
    if dialogs.or_off_without_a_person() == Dialogs::Off {
        return Err(StoreError::Denied(KeychainDenied { code: -25308 }));
    }
    allowed.push_str(&entry);
    allowed.push('\n');
    std::fs::write(&file, allowed).map_err(|error| StoreError::Backend(error.to_string()))
}

/// A keychain entry this build was refused, which the caller treats as
/// absent. A refused build is refused every entry, so one line per process
/// says it, with what to do; the entries themselves are named at debug.
pub fn say_denied(entry: &str, denied: KeychainDenied) {
    progress_once!(
        "# {denied}; until then kurama goes on without the entries it cannot \
         read (RUST_LOG=kurama=debug names them)"
    );
    log_denied(entry, denied);
}

pub fn log_denied(entry: &str, denied: KeychainDenied) {
    tracing::debug!(
        entry,
        code = denied.code,
        "keychain entry skipped: this build may not read it"
    );
}

/// Keychain Services has one switch for its dialogs, for the whole process.
/// Whoever turns it off holds this alone: the dialog of an entry that another
/// thread is using is not refused, and the end of one quiet read does not
/// turn the dialogs on under the next. What may ask shares it.
#[cfg(target_os = "macos")]
static DIALOG_SWITCH: RwLock<()> = RwLock::new(());

#[cfg(target_os = "macos")]
fn with_dialogs<T>(
    dialogs: Dialogs,
    action: impl FnOnce() -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    use security_framework::os::macos::keychain::SecKeychain;
    match dialogs {
        Dialogs::Allowed => {
            let _shared = DIALOG_SWITCH.read().unwrap_or_else(PoisonError::into_inner);
            action()
        }
        Dialogs::Off => {
            let _alone = DIALOG_SWITCH
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            // Dropped first: the switch is on again before the next one has
            // the lock.
            let _off = SecKeychain::disable_user_interaction()
                .map_err(|error| StoreError::Backend(error.to_string()))?;
            action()
        }
    }
}

#[cfg(target_os = "macos")]
fn with_entry<T>(
    service: &str,
    key: &str,
    dialogs: Dialogs,
    action: impl FnOnce(Entry) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    use security_framework::os::macos::keychain::{SecKeychain, SecPreferencesDomain};
    // Keychain Services reads an empty attribute as "any": an empty service
    // or account would find, overwrite or delete some other entry.
    if service.is_empty() || key.is_empty() {
        return Err(StoreError::Backend(
            "a keychain entry needs a service and an account, and one of them is empty".into(),
        ));
    }
    with_dialogs(dialogs.or_off_without_a_person(), || {
        let keychain =
            SecKeychain::default_for_domain(SecPreferencesDomain::User).map_err(backend_error)?;
        action(Entry {
            keychain,
            service,
            key,
        })
    })
}

/// The JSON value of the entry a search found; a missing entry is `None`.
#[cfg(target_os = "macos")]
fn decode_found<T: DeserializeOwned>(
    password: Status<zeroize::Zeroizing<Vec<u8>>>,
) -> Result<Option<T>, StoreError> {
    read_text(password)?
        .map(|password| decode(&password))
        .transpose()
}

/// An entry's password field as text; a missing entry is `None`.
#[cfg(target_os = "macos")]
fn read_text(
    password: Status<zeroize::Zeroizing<Vec<u8>>>,
) -> Result<Option<zeroize::Zeroizing<String>>, StoreError> {
    match password {
        Ok(password) => std::str::from_utf8(&password)
            .map(|text| Some(zeroize::Zeroizing::new(text.to_owned())))
            .map_err(|_| StoreError::Backend("the password is not UTF-8 text".into())),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
        Err(error) => Err(backend_error(error)),
    }
}

/// The JSON in an entry's password field; unreadable JSON is reported
/// without echoing the value.
#[cfg(target_os = "macos")]
fn decode<T: DeserializeOwned>(password: &str) -> Result<T, StoreError> {
    serde_json::from_str(password).map_err(|_| StoreError::InvalidData)
}

#[cfg(all(test, target_os = "macos"))]
#[path = "keychain_tests.rs"]
mod tests;

#[cfg(test)]
#[cfg(not(target_os = "macos"))]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;

    #[test]
    #[serial_test::serial]
    fn native_keychain_reads_report_the_platform_limit() {
        let fake_dir = std::env::var_os("KURAMA_TEST_KEYCHAIN_SECRET_DIR");
        test_env::remove("KURAMA_TEST_KEYCHAIN_SECRET_DIR");
        let result = load_secret("kurama-unused", "unused", Dialogs::Allowed);
        test_env::set_or_remove("KURAMA_TEST_KEYCHAIN_SECRET_DIR", fake_dir);
        let Err(StoreError::Backend(message)) = result else {
            panic!("native keychain reads must report the unsupported platform");
        };
        assert!(message.contains("only available on macOS"));
        assert!(message.contains("OP_SERVICE_ACCOUNT_TOKEN"));
    }
}
