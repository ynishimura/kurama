//! The files of the current directory that kurama opens by their path: names and sizes only, no file is opened and no subdirectory is read.

use std::path::{Path, PathBuf};

use crate::domain::functions::found_file::{FoundKind, found_kind, is_pattern};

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
    /// There are more files than the ones listed.
    pub more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkingDirectory {
    pub databases: FoundFiles,
    pub data: FoundFiles,
    pub descriptions: FoundFiles,
}

/// The current directory's files, without the ones `is_known` says are listed
/// already: it is asked about the path a file has here and, for a link, about
/// the one it leads to. A directory that cannot be read has none: the list is
/// an offer, not a request that can fail.
pub fn find_files(is_known: impl Fn(FoundKind, &Path) -> bool) -> WorkingDirectory {
    find_files_in(Path::new("."), MAX_FILES, is_known)
}

fn find_files_in(
    directory: &Path,
    limit: usize,
    is_known: impl Fn(FoundKind, &Path) -> bool,
) -> WorkingDirectory {
    let Ok(directory) = directory.canonicalize() else {
        return WorkingDirectory::default();
    };
    let (mut databases, mut data, mut descriptions) = (Vec::new(), Vec::new(), Vec::new());
    for entry in std::fs::read_dir(&directory)
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(kind) = found_kind(&name) else {
            continue;
        };
        match kind {
            FoundKind::Sqlite => &mut databases,
            FoundKind::Data(_) => &mut data,
            FoundKind::Description => &mut descriptions,
        }
        .push((kind, name));
    }
    let first = |names| first_files(&directory, names, limit, &is_known);
    WorkingDirectory {
        databases: first(databases),
        data: first(data),
        descriptions: first(descriptions),
    }
}

/// The first `limit` files by name, and whether there is one more. The names
/// after that one are not looked at, however many the directory has.
fn first_files(
    directory: &Path,
    mut names: Vec<(FoundKind, String)>,
    limit: usize,
    is_known: &impl Fn(FoundKind, &Path) -> bool,
) -> FoundFiles {
    names.sort_by(|(_, a), (_, b)| a.cmp(b));
    let mut found = names.into_iter().filter_map(|(kind, name)| {
        let here = directory.join(&name);
        if is_known(kind, &here) {
            return None;
        }
        let path = here.canonicalize().ok()?;
        if path != here && is_known(kind, &path) {
            return None;
        }
        // `kurama data` refuses both, whichever directory holds the glob
        // character.
        let opens = |path: &Path| path.to_str().is_some_and(|path| !is_pattern(path));
        if matches!(kind, FoundKind::Data(_)) && !(opens(&here) && opens(&path)) {
            return None;
        }
        let metadata = path.metadata().ok()?;
        metadata.is_file().then_some(FoundFile {
            name,
            path,
            size: metadata.len(),
            kind,
        })
    });
    let files = found.by_ref().take(limit).collect();
    FoundFiles {
        files,
        more: found.next().is_some(),
    }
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
        std::fs::write(at("openapi.yaml"), "openapi: 3.1.0\n").unwrap();
        std::fs::write(at("package.json"), "{}").unwrap();
        // A directory and a dangling link are not files.
        std::fs::create_dir(at("dir.csv")).unwrap();
        std::fs::write(at("dir.csv").join("deep.csv"), "").unwrap();
        std::os::unix::fs::symlink(at("gone.csv"), at("dangling.csv")).unwrap();
        std::os::unix::fs::symlink(at("b.csv"), at("link.csv")).unwrap();

        let found = find_files_in(directory.path(), 10, |_, _| false);
        assert_eq!(listed(&found.databases), [("a.sqlite", 0)]);
        assert_eq!(listed(&found.data), [("b.csv", 5), ("link.csv", 5)]);
        assert_eq!(listed(&found.descriptions), [("openapi.yaml", 15)]);
        assert_eq!(found.data.files[0].path, found.data.files[1].path);
        assert!(!found.data.more);
        assert_eq!(
            find_files_in(&at("nowhere"), 10, |_, _| false),
            WorkingDirectory::default()
        );
    }

    #[test]
    fn each_kind_is_cut_on_its_own_and_says_so() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["c.csv", "a.csv", "b.csv", "z.sqlite"] {
            std::fs::write(directory.path().join(name), "").unwrap();
        }
        let find = |limit| find_files_in(directory.path(), limit, |_, _| false);
        let found = find(2);
        assert_eq!(listed(&found.data), [("a.csv", 0), ("b.csv", 0)]);
        assert!(found.data.more);
        assert_eq!(listed(&found.databases), [("z.sqlite", 0)]);
        assert!(!found.databases.more);
        assert!(!find(3).data.more);
    }

    /// What is not listed takes no place of what is.
    #[test]
    fn only_listed_files_count_towards_the_cut() {
        let directory = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let at = |name: &str| directory.path().join(name);
        let store = elsewhere.path().canonicalize().unwrap().join("store");
        std::fs::write(&store, "").unwrap();
        std::fs::create_dir(at("a.csv")).unwrap();
        for name in ["log-1.csv", "log-2.csv", "z.csv"] {
            std::fs::write(at(name), "").unwrap();
        }
        std::os::unix::fs::symlink(&store, at("linked.csv")).unwrap();

        let found = find_files_in(directory.path(), 1, |kind, path| {
            assert_ne!(kind, FoundKind::Sqlite);
            path == store || path.to_string_lossy().contains("/log-")
        });
        assert_eq!(listed(&found.data), [("z.csv", 0)]);
        assert!(!found.data.more);
    }

    /// `kurama data` reads the directory as a part of the pattern, `kurama db`
    /// and `kurama api` open the path as it is.
    #[test]
    fn a_directory_named_like_a_pattern_offers_no_data_file() {
        let directory = tempfile::tempdir().unwrap();
        let odd = directory.path().join("app [slug]");
        std::fs::create_dir(&odd).unwrap();
        for name in ["a.csv", "a.db", "openapi.json"] {
            std::fs::write(odd.join(name), "").unwrap();
        }
        std::fs::write(directory.path().join("plain.csv"), "").unwrap();
        std::os::unix::fs::symlink(directory.path().join("plain.csv"), odd.join("link.csv"))
            .unwrap();
        let found = find_files_in(&odd, 10, |_, _| false);
        assert_eq!(listed(&found.data), []);
        assert_eq!(listed(&found.databases), [("a.db", 0)]);
        assert_eq!(listed(&found.descriptions), [("openapi.json", 0)]);
    }

    fn listed(found: &FoundFiles) -> Vec<(&str, u64)> {
        found
            .files
            .iter()
            .map(|file| (file.name.as_str(), file.size))
            .collect()
    }
}
