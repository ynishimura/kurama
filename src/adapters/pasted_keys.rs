//! The keys a person pasted for an `[auth.*]`, by the name of the source: the
//! credential store of this run under the service `kurama-secret`.
//!
//! The sessions and the tokens beside them are caches. A pasted key is none:
//! kurama cannot fetch it again, so a store that forgets does not get one,
//! only a person who gives a new key replaces one, and a key that cannot be
//! read is an error and no missing key.

use serde::{Deserialize, Serialize};

use super::credential_store::{self, Kept};
use super::keychain::Dialogs;
use crate::domain::types::{Secret, Timestamp};
use crate::ports::PastedKeyError;

const SERVICE: &str = "kurama-secret";

#[derive(Serialize)]
struct Entry<'a> {
    key: &'a str,
}

impl Kept for Entry<'_> {
    fn ends_at(&self) -> Option<Timestamp> {
        None
    }
}

#[derive(Deserialize)]
struct StoredEntry {
    key: String,
}

/// Where the key of the source `name` is kept, as a person calls it.
pub fn find_store(name: &str) -> Result<&'static str, PastedKeyError> {
    let why = match credential_store::choose_store() {
        Ok(store) if store.is_lasting() => return Ok(store.name()),
        Ok(store) => format!("the {} is empty after a reboot", store.name()),
        Err(reason) => reason.to_string(),
    };
    Err(PastedKeyError::NoStore {
        name: name.to_owned(),
        why,
    })
}

pub fn load(name: &str) -> Result<Secret, PastedKeyError> {
    find(name)?.ok_or_else(|| PastedKeyError::Missing {
        name: name.to_owned(),
    })
}

/// The key of `name`, or `None` where there is none for sure.
pub fn find(name: &str) -> Result<Option<Secret>, PastedKeyError> {
    read(name, Dialogs::Allowed)
}

/// Whether `name` has a key, for a list: nobody is asked for it.
pub fn look_up(name: &str) -> Result<bool, PastedKeyError> {
    read(name, Dialogs::Off).map(|key| key.is_some())
}

fn read(name: &str, dialogs: Dialogs) -> Result<Option<Secret>, PastedKeyError> {
    let store = find_store(name)?;
    match credential_store::load_json::<StoredEntry>(SERVICE, name, dialogs) {
        Ok(entry) => Ok(entry.map(|entry| Secret::new(entry.key))),
        Err(why) => Err(PastedKeyError::Unreadable {
            name: name.to_owned(),
            store,
            why,
        }),
    }
}

/// Whether there is a key for `name`, one that cannot be read included.
pub fn is_kept(name: &str) -> bool {
    !matches!(
        look_up(name),
        Ok(false) | Err(PastedKeyError::NoStore { .. })
    )
}

/// Keep the key a person just gave, in place of the one that was there.
pub fn store(name: &str, key: &Secret) -> Result<(), PastedKeyError> {
    let store = find_store(name)?;
    credential_store::store_json(SERVICE, name, &Entry { key: key.expose() }).map_err(|why| {
        PastedKeyError::NotChanged {
            name: name.to_owned(),
            store,
            why,
        }
    })
}

/// Removing a key that is not there is not an error.
pub fn remove(name: &str) -> Result<(), PastedKeyError> {
    let store = find_store(name)?;
    credential_store::remove(SERVICE, name).map_err(|why| PastedKeyError::NotChanged {
        name: name.to_owned(),
        store,
        why,
    })
}
