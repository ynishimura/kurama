//! Which files of a directory kurama opens without a configuration, told by their names alone: what the home screen lists as found here.

use super::openapi::sanitize_text;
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
/// a name the screen would not show as it is, and a data file `kurama data`
/// refuses because DuckDB would read its name as a pattern.
pub fn found_kind(name: &str) -> Option<FoundKind> {
    if name.starts_with('.') || sanitize_text(name) != name {
        return None;
    }
    if has_sqlite_extension(name) {
        return Some(FoundKind::Sqlite);
    }
    if is_pattern(name) {
        return None;
    }
    DataFormat::from_path(name).map(FoundKind::Data)
}

/// Whether DuckDB would read a path as a pattern for several files.
pub fn is_pattern(path: &str) -> bool {
    path.contains(['*', '?', '['])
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
            // Shown as `invoicegpj.csv` by a terminal that follows it.
            ("invoice\u{202e}vsc.gpj.csv", None),
            ("report[1].csv", None),
            ("what?.csv", None),
            ("star*.csv", None),
            ("copy[1].db", Some(FoundKind::Sqlite)),
        ] {
            assert_eq!(found_kind(name), kind, "{name:?}");
        }
    }

    #[test]
    fn a_glob_character_makes_a_path_a_pattern() {
        for path in ["*.csv", "what?.csv", "app [slug]/a.csv"] {
            assert!(is_pattern(path), "{path}");
        }
        assert!(!is_pattern("dir/{a,b}].csv"));
    }

    #[test]
    fn a_sqlite_extension_is_the_end_of_a_path_in_any_case() {
        for path in ["app.db", "dir/App.SQLite", "/data/app.sqlite3"] {
            assert!(has_sqlite_extension(path), "{path}");
        }
        for path in ["app.db.csv", "db", "app.sqlite-wal"] {
            assert!(!has_sqlite_extension(path), "{path}");
        }
    }
}
