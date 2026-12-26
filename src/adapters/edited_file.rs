//! A settings file of the person's, read and later replaced whole: config.toml and `~/.aws/config`. The save takes a short lock beside the file, refuses when the file is no longer what was read, and renames a temporary file from the same directory over it. The mode it had (0600 for a new file) is kept, and a symbolic link at the path keeps pointing where it did, even at a file that does not exist yet.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::adapters::error::CoreError;

/// A save that did not happen. The file was not changed either way.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error("cannot save {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{} changed after kurama read it; nothing was written", path.display())]
    Changed { path: PathBuf },
    /// The new text would not be what the save is for.
    #[error("nothing was written to {}: {why}", path.display())]
    Refused { path: PathBuf, why: String },
}

/// The file as it was read before an edit.
#[derive(Debug)]
pub struct EditedFile {
    /// The path kurama was given.
    path: PathBuf,
    /// The file that is replaced: `path`, or where a symbolic link at `path`
    /// points.
    target: PathBuf,
    /// What was read; `None` when there was no file.
    original: Option<String>,
}

impl EditedFile {
    /// The file at `path`; an absent one is empty.
    pub fn read(path: PathBuf) -> Result<Self, CoreError> {
        // A link to a file that does not exist yet keeps pointing there: the
        // file is created where it points.
        let target = match fs::read_link(&path) {
            Ok(link) => fs::canonicalize(&path).unwrap_or_else(|_| match path.parent() {
                Some(parent) => parent.join(link),
                None => link,
            }),
            Err(_) => path.clone(),
        };
        let original = match fs::read_to_string(&target) {
            Ok(content) => Some(content),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(CoreError::config(format!(
                    "cannot read {}: {error}",
                    path.display()
                )));
            }
        };
        Ok(Self {
            path,
            target,
            original,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The text read; empty when there was no file.
    pub fn content(&self) -> &str {
        self.original.as_deref().unwrap_or_default()
    }

    /// Replace the file with `candidate`, unless it is no longer what was read.
    pub fn save(&self, candidate: &str) -> Result<(), WriteError> {
        self.lock()?.write(candidate)
    }

    fn io_error(&self, source: std::io::Error) -> WriteError {
        WriteError::Io {
            path: self.target.clone(),
            source,
        }
    }

    fn directory(&self) -> &Path {
        match self.target.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        }
    }

    /// The right to write the file, unless it is no longer what was read. Two
    /// kurama processes compare and replace one after the other.
    pub fn lock(&self) -> Result<LockedFile<'_>, WriteError> {
        let target = &self.target;
        let io = |source| self.io_error(source);
        let directory = self.directory();
        create_private_directory(directory).map_err(io)?;
        let lock = File::open(directory).map_err(io)?;
        lock.lock().map_err(io)?;
        // For writing too: a file that a person made read-only stays theirs.
        let opened = OpenOptions::new().read(true).write(true).open(target);
        let current = match opened.and_then(std::io::read_to_string) {
            Ok(content) => Some(content),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(io(error)),
        };
        if current != self.original {
            return Err(WriteError::Changed {
                path: target.clone(),
            });
        }
        Ok(LockedFile {
            file: self,
            _lock: lock,
        })
    }
}

/// The file, which no other kurama process writes while this is there.
pub struct LockedFile<'a> {
    file: &'a EditedFile,
    _lock: File,
}

impl LockedFile<'_> {
    pub fn write(self, candidate: &str) -> Result<(), WriteError> {
        let target = &self.file.target;
        let directory = self.file.directory();
        let mode = match fs::metadata(target) {
            Ok(metadata) => metadata.permissions().mode() & 0o7777,
            Err(_) => 0o600,
        };
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let temporary = directory.join(format!(".{name}.{}.tmp", std::process::id()));
        let written =
            write_file(&temporary, candidate, mode).and_then(|()| fs::rename(&temporary, target));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map_err(|source| self.file.io_error(source))
    }
}

/// What goes between `content` and a section put after it, so that a blank line
/// is before the section and every byte of `content` stays.
pub fn separator(content: &str) -> &'static str {
    match content {
        "" => "",
        _ if content.ends_with("\n\n") => "",
        _ if content.ends_with('\n') => "\n",
        _ => "\n\n",
    }
}

/// `directory` and those above it, for the owner alone where they are new.
pub fn create_private_directory(directory: &Path) -> std::io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
}

fn write_file(path: &Path, content: &str, mode: u32) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(content.as_bytes())?;
    file.set_permissions(Permissions::from_mode(mode))?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXISTING: &str = "# mine\n[core]\nlog_level = \"debug\"   # keep this";
    const EDITED: &str = "# mine\n[core]\n";

    fn file_with(dir: &Path, content: Option<&str>) -> PathBuf {
        let path = dir.join("config.toml");
        if let Some(content) = content {
            fs::write(&path, content).unwrap();
        }
        path
    }

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_save_replaces_the_file_and_keeps_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), Some(EXISTING));
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();
        let file = EditedFile::read(path.clone()).unwrap();
        file.save(EDITED).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
        assert_eq!(mode_of(&path), 0o640);
        let left: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(left.len(), 1, "no temporary file is left");
    }

    #[test]
    fn a_new_file_and_its_directory_are_created_for_the_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kurama").join("config.toml");
        let file = EditedFile::read(path.clone()).unwrap();
        file.save(EDITED).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), EDITED);
        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(mode_of(path.parent().unwrap()), 0o700);
    }

    #[test]
    fn a_symbolic_link_keeps_pointing_at_the_file_it_named() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles.toml");
        fs::write(&real, EXISTING).unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let file = EditedFile::read(link.clone()).unwrap();
        file.save(EDITED).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), EDITED);
    }

    #[test]
    fn a_link_to_a_file_that_does_not_exist_yet_creates_it_where_it_points() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("dotfiles")).unwrap();
        let link = dir.path().join("config.toml");
        std::os::unix::fs::symlink("dotfiles/kurama.toml", &link).unwrap();
        let file = EditedFile::read(link.clone()).unwrap();
        file.save(EDITED).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("dotfiles/kurama.toml")).unwrap(),
            EDITED
        );
    }

    #[test]
    fn a_file_changed_after_it_was_read_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), Some(EXISTING));
        let file = EditedFile::read(path.clone()).unwrap();
        fs::write(&path, "[core]\n# edited elsewhere\n").unwrap();
        let error = file.save(EDITED).unwrap_err();
        assert!(
            matches!(&error, WriteError::Changed { path: named } if *named == path),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[core]\n# edited elsewhere\n"
        );
    }

    /// Another kurama process is between its comparison and its rename.
    #[test]
    fn a_save_waits_for_the_one_that_holds_the_lock_and_then_compares() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), Some(EXISTING));
        let file = EditedFile::read(path.clone()).unwrap();
        let other = File::open(dir.path()).unwrap();
        other.lock().unwrap();
        std::thread::scope(|scope| {
            let (saved, outcome) = std::sync::mpsc::channel();
            scope.spawn(move || saved.send(file.save(EDITED)));
            let waited = outcome.recv_timeout(std::time::Duration::from_millis(200));
            assert!(waited.is_err(), "{waited:?}");
            fs::write(&path, "[core]\n# edited elsewhere\n").unwrap();
            other.unlock().unwrap();
            let error = outcome.recv().unwrap().unwrap_err();
            assert!(matches!(error, WriteError::Changed { .. }), "{error}");
        });
    }

    /// Its directory would let it be replaced.
    #[test]
    fn a_file_a_person_made_read_only_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), Some(EXISTING));
        fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
        let file = EditedFile::read(path.clone()).unwrap();
        let error = file.save(EDITED).unwrap_err();
        assert!(matches!(error, WriteError::Io { .. }), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), EXISTING);
        assert_eq!(mode_of(&path), 0o444);
    }

    #[test]
    fn a_directory_that_cannot_be_written_fails_and_leaves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), Some(EXISTING));
        let file = EditedFile::read(path.clone()).unwrap();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o500)).unwrap();
        let error = file.save(EDITED).unwrap_err();
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(error, WriteError::Io { .. }), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), EXISTING);
    }
}
