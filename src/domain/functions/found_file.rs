//! Which files of a directory kurama opens without a configuration, told by their names alone: what the home screen lists as found here.

use crate::domain::types::dataset::DataFormat;

/// The command that opens a file by its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundKind {
    /// `kurama db <path>`
    Sqlite,
    /// `kurama data <path>`
    Data(DataFormat),
}

/// What `name` can be opened as; `None` for any other file, a hidden one,
/// and a name that would write a control character to the screen.
pub fn found_kind(name: &str) -> Option<FoundKind> {
    if name.starts_with('.') || name.chars().any(char::is_control) {
        return None;
    }
    if has_sqlite_extension(name) {
        return Some(FoundKind::Sqlite);
    }
    DataFormat::from_path(name).map(FoundKind::Data)
}

/// Whether a path ends as a SQLite file does, case-insensitively.
pub fn has_sqlite_extension(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".db", ".sqlite", ".sqlite3"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_which_command_opens_the_file() {
        for (name, kind) in [
            ("app.sqlite3", Some(FoundKind::Sqlite)),
            ("APP.DB", Some(FoundKind::Sqlite)),
            ("orders.csv.gz", Some(FoundKind::Data(DataFormat::Csv))),
            ("events.ndjson", Some(FoundKind::Data(DataFormat::Jsonl))),
            ("t.PARQUET", Some(FoundKind::Data(DataFormat::Parquet))),
            ("notes.txt", None),
            ("package.json", None),
            ("csv", None),
            (".cache.db", None),
            ("a\u{1b}[31m.csv", None),
            ("two\nlines.csv", None),
        ] {
            assert_eq!(found_kind(name), kind, "{name:?}");
        }
    }
}
