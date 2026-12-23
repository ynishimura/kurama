//! The persistent keyring the Linux kernel holds for every user: one key per `(service, key)`, which the kernel drops when its credential ends.
//!
//! It needs no desktop, no daemon and no person: there is no dialog, so it
//! serves a run over SSH and an agent's, as the keychain of macOS does. It is
//! kernel memory, gone at a reboot, or when no run asked for it for
//! `kernel.keys.persistent_keyring_expiry` seconds (three days).
//!
//! Every call links the keyring to the one of its own thread and so possesses
//! the keys. That link ends with the thread, and no command kurama starts
//! inherits it. A key grants its possessor alone: another user gets EACCES,
//! and so does a process of the same user that has only the id of the key.
//! That is no wall between programs of one user, any of which can link its
//! persistent keyring as kurama does, nor against root.

#![cfg(target_os = "linux")]

use linux_keyutils::{
    Key, KeyError, KeyPermissionsBuilder, KeyRing, KeyRingIdentifier, Permission,
};
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::clock;
use super::credential_store::Kept;
use crate::domain::types::NotKept;
use crate::ports::StoreError;

/// What a key of the type `user` holds. The quota of the user, 20000 bytes
/// unless root raised it, usually ends first.
const MAX_VALUE_BYTES: usize = 32767;

/// What a new entry leaves of the quota. A run needs nine bytes of it to open
/// the keyring, for the one of its thread and the link in it. Without them
/// `logout` could not make room either.
const ROOM_TO_OPEN: usize = 64;

/// The keyring of this user. A container's seccomp profile answers EPERM, a
/// kernel without it ENOSYS or EOPNOTSUPP. The link takes a little of the
/// quota, see `ROOM_TO_OPEN`.
pub fn open_keyring() -> Result<KeyRing, NotKept> {
    KeyRing::get_persistent(KeyRingIdentifier::Thread).map_err(|error| match error {
        KeyError::QuotaExceeded => NotKept::KernelKeyringFull,
        error => {
            tracing::debug!("the kernel gives no persistent keyring: {error}");
            NotKept::KernelRefused
        }
    })
}

fn describe(service: &str, key: &str) -> String {
    format!("{service}:{key}")
}

fn call_failed(error: KeyError) -> StoreError {
    match error {
        KeyError::QuotaExceeded => NotKept::KernelKeyringFull.into(),
        error => StoreError::Backend(format!("the kernel keyring answers {error}")),
    }
}

fn find(service: &str, key: &str) -> Result<Option<Key>, StoreError> {
    match open_keyring()?.search(&describe(service, key)) {
        Ok(found) => Ok(Some(found)),
        // Revoked is what the kernel calls a key `remove` invalidated, for the
        // moment until it is collected.
        Err(KeyError::KeyDoesNotExist | KeyError::KeyExpired | KeyError::KeyRevoked) => Ok(None),
        Err(error) => Err(call_failed(error)),
    }
}

pub fn load_json<T: DeserializeOwned>(service: &str, key: &str) -> Result<Option<T>, StoreError> {
    let Some(found) = find(service, key)? else {
        return Ok(None);
    };
    let json = Zeroizing::new(found.read_to_vec().map_err(call_failed)?);
    serde_json::from_slice(&json).map_err(|_| StoreError::InvalidData)
}

/// Replaces what is there, its timeout included. What could not be replaced is
/// out of date, a spent refresh token for one, and is removed.
pub fn store_json<T: Kept>(service: &str, key: &str, value: &T) -> Result<(), StoreError> {
    replace(service, key, value).or_else(|error| remove(service, key).and(Err(error)))
}

fn replace<T: Kept>(service: &str, key: &str, value: &T) -> Result<(), StoreError> {
    let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| StoreError::InvalidData)?);
    if json.len() > MAX_VALUE_BYTES {
        return Err(StoreError::TooLong(MAX_VALUE_BYTES));
    }
    let keyring = open_keyring()?;
    let name = describe(service, key);
    // Blanks after a JSON text take the room, and the second call gives it back.
    let with_room = Zeroizing::new([json.as_slice(), &[b' '; ROOM_TO_OPEN]].concat());
    let with_room = &with_room[..with_room.len().min(MAX_VALUE_BYTES)];
    keyring.add_key(&name, with_room).map_err(call_failed)?;
    let stored = keyring
        .add_key(&name, json.as_slice())
        .map_err(call_failed)?;
    let possessor_only = KeyPermissionsBuilder::builder().posessor(Permission::ALL);
    stored
        .set_perms(possessor_only.build())
        .map_err(call_failed)?;
    if let Some(ends_at) = value.ends_at() {
        // The kernel takes 0 for "never", and counts in 32 bits.
        let seconds = (ends_at - clock::now()).num_seconds();
        let seconds = seconds.clamp(1, u32::MAX.into());
        stored.set_timeout(seconds as usize).map_err(call_failed)?;
    }
    Ok(())
}

/// Not an unlink, which would leave the key to a process that has it linked.
pub fn remove(service: &str, key: &str) -> Result<(), StoreError> {
    match find(service, key)? {
        Some(found) => found.invalidate().map_err(call_failed),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{TimeDelta, Timestamp};

    const SERVICE: &str = "kurama-test";

    /// The key the second process of `kernel_keyring_round_trip` reads.
    const SECOND_PROCESS: &str = "KURAMA_ROUND_TRIP_KEY";

    #[derive(serde::Serialize)]
    #[serde(transparent)]
    struct Entry<'a> {
        value: &'a str,
        #[serde(skip)]
        ends_at: Option<Timestamp>,
    }

    impl Kept for Entry<'_> {
        fn ends_at(&self) -> Option<Timestamp> {
            self.ends_at
        }
    }

    /// In the real keyring of whoever runs the tests. In CI a kernel that
    /// refuses it is a failure: nothing would have been tested.
    #[test]
    fn kernel_keyring_round_trip() {
        if let Err(refused) = open_keyring() {
            assert!(std::env::var_os("CI").is_none(), "{refused}");
            eprintln!("nothing tested: {refused}");
            return;
        }
        let id = format!("round-trip-{}", std::process::id());
        let load = |id: &str| load_json::<String>(SERVICE, id);
        let store = |id: &str, value: &str, seconds: Option<i64>| {
            let ends_at = seconds.map(|seconds| clock::now() + TimeDelta::seconds(seconds));
            store_json(SERVICE, id, &Entry { value, ends_at })
        };

        assert_eq!(load(&id), Ok(None));
        store(&id, "first", None).unwrap();
        store(&id, "replacement", None).unwrap();
        assert_eq!(load(&id), Ok(Some("replacement".into())));
        assert_eq!(read_in_a_second_process(&id), "Ok(Some(\"replacement\"))");

        // The key is its possessor's: no view, read or search for the user,
        // the group and others.
        let found = find(SERVICE, &id).unwrap().unwrap();
        assert_eq!(found.metadata().unwrap().get_perms().bits(), 0x3f00_0000);

        // A credential that ends takes its key with it, and one that has
        // ended is not kept for good. A new one starts a new clock.
        let short = format!("{id}-short");
        store(&short, "ended", Some(-5)).unwrap();
        store(&id, "short", Some(1)).unwrap();
        assert_eq!(load(&id), Ok(Some("short".into())));
        std::thread::sleep(std::time::Duration::from_millis(2100));
        assert_eq!(load(&short), Ok(None));
        assert_eq!(load(&id), Ok(None));
        store(&id, "again", None).unwrap();
        assert_eq!(load(&id), Ok(Some("again".into())));
        // Longer than the kernel counts (`expires_in` is the server's word).
        store(&id, "for centuries", Some(9_999_999_999)).unwrap();
        assert_eq!(load(&id), Ok(Some("for centuries".into())));

        // What does not fit, over the default quota of a user or over what a
        // key holds, takes the value it was to replace with it: that one is
        // out of date, a spent refresh token for one.
        let full = StoreError::from(NotKept::KernelKeyringFull);
        let quota = store(&id, &"x".repeat(MAX_VALUE_BYTES - 2), None);
        assert_eq!(quota, Err(full.clone()), "as root, or with a raised quota?");
        assert_eq!(load(&id), Ok(None));
        store(&id, "short", None).unwrap();
        let oversized = store(&id, &"x".repeat(MAX_VALUE_BYTES - 1), None);
        assert_eq!(oversized, Err(StoreError::TooLong(MAX_VALUE_BYTES)));
        assert_eq!(load(&id), Ok(None));

        // Each at once, before the kernel has collected what was removed.
        for _ in 0..20 {
            remove(SERVICE, &id).unwrap();
            assert_eq!(load(&id), Ok(None));
            store(&id, "after", None).unwrap();
            assert_eq!(load(&id), Ok(Some("after".into())));
        }
        remove(SERVICE, &id).unwrap();
        remove(SERVICE, &id).unwrap();
        assert_eq!(read_in_a_second_process(&id), "Ok(None)");

        // The next run finds room to open the keyring, whatever this one keeps.
        let filler = format!("{id}-filler");
        let around = describe(SERVICE, &filler).len() + "\0\"\"".len();
        let quota = store(&filler, &"x".repeat(unused_bytes() - around), Some(60));
        assert_eq!(quota, Err(full.clone()));
        let value = "x".repeat(unused_bytes() - around - ROOM_TO_OPEN);
        store(&filler, &value, Some(60)).unwrap();
        let read = read_in_a_second_process(&filler);
        assert_eq!(read, format!("Ok(Some({value:?}))"));

        // Where another program takes that room too, the keyring is full and
        // not refused.
        let rest = "x".repeat(unused_bytes() - "rest\0".len());
        let rest = open_keyring().unwrap().add_key("rest", &rest).unwrap();
        let read = read_in_a_second_process(&filler);
        rest.invalidate().unwrap();
        assert_eq!(read, "Err(NotKept(KernelKeyringFull))");
        remove(SERVICE, &filler).unwrap();
    }

    /// What the quota of this user leaves once the kernel has collected what
    /// was removed, from the last field of the line
    /// `1000: 5 5/5 4/200 174/20000`.
    fn unused_bytes() -> usize {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let uid = rustix::process::getuid().as_raw();
        let users = std::fs::read_to_string("/proc/key-users").unwrap();
        let mut lines = users.lines().map(|line| line.split_once(':').unwrap());
        let (_, counts) = lines.find(|(id, _)| id.trim() == uid.to_string()).unwrap();
        let (used, limit) = counts.rsplit(' ').next().unwrap().split_once('/').unwrap();
        limit.parse::<usize>().unwrap() - used.parse::<usize>().unwrap()
    }

    fn read_in_a_second_process(id: &str) -> String {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--ignored", "--nocapture"])
            .arg("adapters::kernel_keyring::tests::second_process_of_the_round_trip")
            .env(SECOND_PROCESS, id)
            .output()
            .unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        let mut lines = printed.lines();
        let read = lines.find_map(|line| line.split_once("read: "));
        read.unwrap_or_else(|| panic!("{printed}")).1.to_owned()
    }

    #[test]
    #[ignore = "started by kernel_keyring_round_trip"]
    fn second_process_of_the_round_trip() {
        let id = std::env::var(SECOND_PROCESS).unwrap();
        println!("read: {:?}", load_json::<String>(SERVICE, &id));
    }
}
