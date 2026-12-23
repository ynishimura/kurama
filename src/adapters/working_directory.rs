//! The files of the current directory that kurama opens by their path: names and sizes only, no file is opened and no subdirectory is read.

use std::path::{Path, PathBuf};

use crate::domain::functions::found_file::{FoundKind, found_kind};

/// Directory entries looked at, and files listed. A directory with more is
/// not one a person picks a file from by reading a list.
const MAX_ENTRIES: usize = 10_000;
const MAX_FILES: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub name: String,
    /// Where it is, symbolic links resolved: two names of one file are equal.
    pub path: PathBuf,
    pub size: u64,
    pub kind: FoundKind,
}

/// The current directory's files, by name. A directory that cannot be read
/// has none: the list is an offer, not a request that can fail.
pub fn find_files() -> Vec<FoundFile> {
    find_files_in(Path::new("."))
}

fn find_files_in(directory: &Path) -> Vec<FoundFile> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<FoundFile> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let kind = found_kind(&name)?;
            let path = entry.path().canonicalize().ok()?;
            let metadata = path.metadata().ok()?;
            metadata.is_file().then_some(FoundFile {
                name,
                path,
                size: metadata.len(),
                kind,
            })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files.truncate(MAX_FILES);
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_the_directory_itself_are_found() {
        let directory = tempfile::tempdir().unwrap();
        let at = |name: &str| directory.path().join(name);
        std::fs::write(at("b.csv"), "id\n1\n").unwrap();
        std::fs::write(at("a.sqlite"), "").unwrap();
        std::fs::write(at("notes.txt"), "").unwrap();
        // A directory, a FIFO-like name and a dangling link are not files.
        std::fs::create_dir(at("dir.csv")).unwrap();
        std::fs::write(at("dir.csv").join("deep.csv"), "").unwrap();
        std::os::unix::fs::symlink(at("gone.csv"), at("dangling.csv")).unwrap();
        std::os::unix::fs::symlink(at("b.csv"), at("link.csv")).unwrap();

        let found = find_files_in(directory.path());
        let names: Vec<(&str, u64)> = found
            .iter()
            .map(|file| (file.name.as_str(), file.size))
            .collect();
        assert_eq!(names, [("a.sqlite", 0), ("b.csv", 5), ("link.csv", 5)]);
        assert_eq!(found[1].path, found[2].path);
        assert_eq!(find_files_in(&at("nowhere")), []);
    }
}
