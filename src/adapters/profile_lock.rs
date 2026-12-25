//! Per-profile lock that serializes token load, refresh and store across
//! kurama processes, so ten parallel `kurama api` calls refresh once.
//!
//! An advisory lock (`flock(2)` on Unix) on `<dir>/<profile>.lock`; the
//! file holds nothing. A second one on `<dir>/<profile>.login` says that the
//! holder waits for a person; like the first it ends with its process.

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub struct ProfileLock {
    /// Held open for the guard's lifetime; closing it releases the lock.
    _file: File,
}

impl ProfileLock {
    /// Blocks until the lock is free; `on_wait` runs once when another
    /// process holds it.
    pub fn acquire(dir: &Path, profile: &str, on_wait: impl FnOnce()) -> std::io::Result<Self> {
        if let Some(lock) = Self::try_acquire(dir, profile)? {
            return Ok(lock);
        }
        on_wait();
        let file = open_lock_file(&lock_path(dir, profile))?;
        file.lock()?;
        Ok(Self { _file: file })
    }

    /// The lock, or `None` at once when another process holds it.
    pub fn try_acquire(dir: &Path, profile: &str) -> std::io::Result<Option<Self>> {
        let file = open_lock_file(&lock_path(dir, profile))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Says, for as long as it is held, that the holder of the lock of
    /// `profile`, which the caller is, waits for a person to log in.
    pub fn mark_login(dir: &Path, profile: &str) -> std::io::Result<Self> {
        let file = open_lock_file(&login_path(dir, profile))?;
        // Only a run that looks can have it, for a moment.
        file.lock()?;
        Ok(Self { _file: file })
    }

    /// Whether the holder of the lock of `profile` waits for a person to log
    /// in. Runs that look at one moment do not see one another.
    pub fn is_login_open(dir: &Path, profile: &str) -> bool {
        File::open(login_path(dir, profile))
            .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }
}

fn open_lock_file(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}

fn login_path(dir: &Path, profile: &str) -> PathBuf {
    lock_path(dir, profile).with_extension("login")
}

/// `<dir>/<profile>.lock`, with anything but letters, digits, `.`, `_` and
/// `-` in the profile name replaced by `_`.
pub fn lock_path(dir: &Path, profile: &str) -> PathBuf {
    let name: String = profile
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("{name}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[test]
    fn the_lock_excludes_a_second_holder_until_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let held = ProfileLock::acquire(dir.path(), "github", || {}).unwrap();
        let other = File::open(lock_path(dir.path(), "github")).unwrap();
        assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        drop(held);
        // Waits: a process another test starts holds a copy of the file
        // between its fork and its exec.
        other.lock().unwrap();
    }

    #[test]
    fn waiting_for_a_held_lock_is_announced_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut waited = false;
        let held = ProfileLock::acquire(dir.path(), "github", || waited = true).unwrap();
        assert!(!waited);
        let announced = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&announced);
        let path = dir.path().to_path_buf();
        let waiter = std::thread::spawn(move || {
            ProfileLock::acquire(&path, "github", || flag.store(true, Ordering::SeqCst)).unwrap();
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(announced.load(Ordering::SeqCst));
        assert!(!waiter.is_finished());
        drop(held);
        waiter.join().unwrap();
    }

    #[test]
    fn an_open_login_is_seen_until_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let _held = ProfileLock::acquire(dir.path(), "github", || {}).unwrap();
        assert!(!ProfileLock::is_login_open(dir.path(), "github"));
        let login = ProfileLock::mark_login(dir.path(), "github").unwrap();
        assert!(ProfileLock::is_login_open(dir.path(), "github"));
        assert!(!ProfileLock::is_login_open(dir.path(), "github.login"));
        drop(login);
        // Another test's process can hold a copy between its fork and exec.
        let looking = File::open(dir.path().join("github.login")).unwrap();
        looking.lock_shared().unwrap();
        assert!(!ProfileLock::is_login_open(dir.path(), "github"));
    }

    #[test]
    fn lock_names_are_file_safe() {
        assert_eq!(
            lock_path(Path::new("/locks"), "my/api name"),
            PathBuf::from("/locks/my_api_name.lock")
        );
    }
}
