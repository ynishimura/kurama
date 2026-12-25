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
    /// `kurama api <path>`
    Description,
}

/// What `name` can be opened as; `None` for any other file, a hidden one,
/// a name the screen would not show as it is, and a data file `kurama data`
/// refuses because DuckDB would read its name as a pattern. Most JSON and
/// YAML files describe no API, so a description is told by its whole name.
pub fn found_kind(name: &str) -> Option<FoundKind> {
    if name.starts_with('.') || sanitize_text(name) != name {
        return None;
    }
    if has_sqlite_extension(name) {
        return Some(FoundKind::Sqlite);
    }
    if has_description_name(name) {
        return Some(FoundKind::Description);
    }
    if is_pattern(name) {
        return None;
    }
    DataFormat::from_path(name).map(FoundKind::Data)
}

/// Whether a file is called `openapi.*` or `swagger.*`, case-insensitively.
fn has_description_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    ["openapi", "swagger"]
        .iter()
        .any(|known| stem.eq_ignore_ascii_case(known))
        && has_description_extension(name)
}

/// Whether the first argument of `kurama api`, when no section has that name,
/// is a path: it has a `/`, or ends as a description file does.
pub fn is_description_path(value: &str) -> bool {
    value.contains('/') || has_description_extension(value)
}

/// Whether the first argument of `kurama db` is a SQLite file and not the name
/// of a `[db.*]`, which none like this has.
pub fn is_sqlite_path(value: &str) -> bool {
    value.contains('/') || has_sqlite_extension(value)
}

/// Whether the first argument of `kurama data` is an input and not the name of
/// a `[data.*]`, which none like this has.
pub fn is_data_path(value: &str) -> bool {
    value.contains('/') || DataFormat::from_path(value).is_some()
}

/// Whether a path ends as an API description does, case-insensitively.
fn has_description_extension(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    [".json", ".yaml", ".yml"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// Whether DuckDB would read a path as a pattern for several files.
pub fn is_pattern(path: &str) -> bool {
    path.contains(['*', '?', '['])
}

/// Whether a path ends as a SQLite file does, case-insensitively.
fn has_sqlite_extension(path: &str) -> bool {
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
            ("openapi.yaml", Some(FoundKind::Description)),
            ("Swagger.JSON", Some(FoundKind::Description)),
            ("openapi.v3.yml", Some(FoundKind::Description)),
            ("openapi-old.yaml", None),
            ("my.openapi.yaml", None),
            ("openapi.csv", Some(FoundKind::Data(DataFormat::Csv))),
            ("openapi.md", None),
            ("openapi", None),
            (".openapi.yaml", None),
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
    fn a_slash_or_a_description_extension_makes_a_path() {
        for path in ["a.json", "API.YAML", "a.yml", "specs/pets", "./pets"] {
            assert!(is_description_path(path), "{path}");
        }
        for name in ["json", "a.json5", "a.yaml.bak", "pets"] {
            assert!(!is_description_path(name), "{name}");
        }
    }

    #[test]
    fn a_slash_or_the_extension_of_a_database_makes_a_path() {
        for path in ["./app", "/tmp/app.db", "app.SQLITE", "dir/app"] {
            assert!(is_sqlite_path(path), "{path}");
        }
        for name in ["app", "orders-dev", "app_pg", "app.csv"] {
            assert!(!is_sqlite_path(name), "{name}");
        }
    }

    #[test]
    fn a_slash_or_the_extension_of_a_data_file_makes_a_path() {
        for path in ["s3://bucket/logs/", "t.CSV", "a.ndjson.gz", "x.parquet"] {
            assert!(is_data_path(path), "{path}");
        }
        for name in ["lake", "sales-2026", "app.db", "t.csv.bak"] {
            assert!(!is_data_path(name), "{name}");
        }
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
