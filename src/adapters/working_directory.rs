//! The files of the current directory that kurama opens by their path: names and sizes only, no file is opened and no subdirectory is read.

use std::path::{Path, PathBuf};

use crate::domain::functions::found_file::{FoundKind, found_kind};

/// Files of one kind listed at most. A directory with more is not one a
/// person picks a file from by reading a list.
const MAX_FILES: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub name: String,
    /// Where it is, symbolic links resolved: two names of one file are equal.
    pub path: PathBuf,
    pub size: u64,
    pub kind: FoundKind,
}

/// Files that one command opens, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundFiles {
    pub files: Vec<FoundFile>,
    /// There are more names than `MAX_FILES`; the rest was not looked at.
    pub more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingDirectory {
    pub databases: FoundFiles,
    pub data: FoundFiles,
}

/// The current directory's files. A directory that cannot be read has none:
/// the list is an offer, not a request that can fail.
pub fn find_files() -> WorkingDirectory {
    find_files_in(Path::new("."), MAX_FILES)
}

fn find_files_in(directory: &Path, limit: usize) -> WorkingDirectory {
    let (databases, data) = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some((found_kind(&name)?, name))
        })
        .partition(|(kind, _)| *kind == FoundKind::Sqlite);
    WorkingDirectory {
        databases: first_files(directory, databases, limit),
        data: first_files(directory, data, limit),
    }
}

/// The first `limit` names, without the ones that are not a file. Only these
/// are asked for their size, however many the directory has.
fn first_files(directory: &Path, mut names: Vec<(FoundKind, String)>, limit: usize) -> FoundFiles {
    names.sort_by(|(_, a), (_, b)| a.cmp(b));
    let more = names.len() > limit;
    let files = names
        .into_iter()
        .take(limit)
        .filter_map(|(kind, name)| {
            let path = directory.join(&name).canonicalize().ok()?;
            let metadata = path.metadata().ok()?;
            metadata.is_file().then_some(FoundFile {
                name,
                path,
                size: metadata.len(),
                kind,
            })
        })
        .collect();
    FoundFiles { files, more }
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
        // A directory and a dangling link are not files.
        std::fs::create_dir(at("dir.csv")).unwrap();
        std::fs::write(at("dir.csv").join("deep.csv"), "").unwrap();
        std::os::unix::fs::symlink(at("gone.csv"), at("dangling.csv")).unwrap();
        std::os::unix::fs::symlink(at("b.csv"), at("link.csv")).unwrap();

        let found = find_files_in(directory.path(), 10);
        assert_eq!(listed(&found.databases), [("a.sqlite", 0)]);
        assert_eq!(listed(&found.data), [("b.csv", 5), ("link.csv", 5)]);
        assert_eq!(found.data.files[0].path, found.data.files[1].path);
        assert!(!found.data.more);
        assert_eq!(
            find_files_in(&at("nowhere"), 10),
            WorkingDirectory::default()
        );
    }

    #[test]
    fn each_kind_is_cut_on_its_own_and_says_so() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["c.csv", "a.csv", "b.csv", "z.sqlite"] {
            std::fs::write(directory.path().join(name), "").unwrap();
        }
        let found = find_files_in(directory.path(), 2);
        assert_eq!(listed(&found.data), [("a.csv", 0), ("b.csv", 0)]);
        assert!(found.data.more);
        assert_eq!(listed(&found.databases), [("z.sqlite", 0)]);
        assert!(!found.databases.more);
    }

    fn listed(found: &FoundFiles) -> Vec<(&str, u64)> {
        found
            .files
            .iter()
            .map(|file| (file.name.as_str(), file.size))
            .collect()
    }
}
