//! The file a person named for a result: written beside its PATH and renamed over it once it is whole.
//!
//! PATH is either what it was or all of the result, whatever ends the run:
//! dropping an `OutputFile` deletes what it wrote. PATH is replaced, not
//! written through: a symlink or a hard link there is replaced by the new
//! file, which has the temporary file's mode 600. No fsync: the rename is
//! atomic against a failed request or write, not against a power loss.

use std::io::{Error, Result, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

pub struct OutputFile {
    file: NamedTempFile,
    path: PathBuf,
}

impl OutputFile {
    pub fn create(path: PathBuf) -> Result<Self> {
        let file = NamedTempFile::new_in(directory_of(&path)).map_err(without_path)?;
        Ok(Self { file, path })
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.file.write_all(bytes).map_err(without_path)
    }

    pub fn keep(self) -> Result<()> {
        self.file
            .persist(&self.path)
            .map(drop)
            .map_err(|error| without_path(error.error))
    }
}

/// PATH's own directory, `.` for a bare name.
fn directory_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// tempfile wraps an OS error in one that ends with the temporary file's
/// random path; the kind is kept and that path dropped.
fn without_path(error: Error) -> Error {
    match error.raw_os_error() {
        Some(_) => error,
        None => Error::from(error.kind()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, bytes: &[u8]) -> Result<OutputFile> {
        let mut file = OutputFile::create(path.to_owned())?;
        file.write(bytes)?;
        Ok(file)
    }

    #[test]
    fn an_output_replaces_the_file_whole_and_a_failure_leaves_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("body.bin");
        std::fs::write(&path, b"the previous, longer content").unwrap();
        drop(write(&path, b"broken off").unwrap());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"the previous, longer content"
        );
        write(&path, b"\x00\xffnew").unwrap().keep().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"\x00\xffnew");

        let error = write(&directory.path().join("missing/body.bin"), b"x")
            .err()
            .unwrap();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        assert!(!error.to_string().contains(".tmp"), "{error}");
        let left: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, ["body.bin"]);
    }

    #[test]
    fn a_bare_name_is_written_in_the_current_directory() {
        assert_eq!(directory_of(Path::new("body.json")), Path::new("."));
        assert_eq!(directory_of(Path::new("out/body.json")), Path::new("out"));
        assert_eq!(directory_of(Path::new("/body.json")), Path::new("/"));
    }
}
