//! Resolve local patterns to bounded input files, with size and modification evidence.
use crate::domain::functions::found_file::is_pattern;
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataRequest, DataSource, InputFile, InvalidInput,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub fn local_file(source: &str, path: &Path) -> Result<InputFile, DataError> {
    let path = path.canonicalize().map_err(|error| DataError::InputIo {
        path: path.to_owned(),
        source: error,
    })?;
    let metadata = fs::metadata(&path).map_err(|error| DataError::InputIo {
        path: path.clone(),
        source: error,
    })?;
    if !metadata.is_file() {
        return Err(InvalidInput::InputNotRegularFile {
            path: path.to_string_lossy().into_owned(),
        }
        .into());
    }
    let uri = path.to_string_lossy().into_owned();
    // With a class in the path (`path_sql`) the engine takes `\` for a `/`.
    if uri.contains('\\') && is_pattern(&uri) {
        return Err(InvalidInput::BackslashInPattern { path: uri }.into());
    }
    Ok(InputFile {
        source: source.into(),
        uri,
        size: metadata.len(),
        etag: None,
        version_id: None,
        modified: metadata
            .modified()
            .ok()
            .map(|time| crate::domain::types::Timestamp::from(time).to_rfc3339()),
    })
}

/// The path or the pattern `path` of a source in `directory`, whose own name is
/// no part of the pattern.
pub fn path_in(directory: &Path, path: &str) -> PathBuf {
    let whole = directory.join(path);
    if whole.exists() || Path::new(path).is_absolute() {
        return whole;
    }
    PathBuf::from(glob::Pattern::escape(&directory.to_string_lossy())).join(path)
}

/// A path that is there is that file, whatever characters it has; any other is
/// a pattern. `examined` counts the candidates of the whole request, so the
/// limit stops resolution before the first candidate past it is opened.
pub fn resolve_local(
    source: &DataSource,
    limits: &DataLimits,
    examined: &mut usize,
) -> Result<Vec<InputFile>, DataError> {
    let named = Path::new(&source.path);
    if named.exists() {
        count_one(examined, limits)?;
        return Ok(vec![local_file(&source.name, named)?]);
    }
    let mut files = Vec::new();
    let paths = glob::glob(&source.path).map_err(|_| InvalidInput::InvalidGlob {
        source_name: source.name.clone(),
        pattern: source.path.clone(),
    })?;
    for path in paths {
        count_one(examined, limits)?;
        let path = path.map_err(|error| DataError::InputIo {
            path: error.path().to_owned(),
            source: error.into(),
        })?;
        files.push(local_file(&source.name, &path)?);
    }
    if files.is_empty() {
        return Err(InvalidInput::NoMatchingInputs {
            source_name: source.name.clone(),
            pattern: source.path.clone(),
        }
        .into());
    }
    Ok(files)
}

fn count_one(examined: &mut usize, limits: &DataLimits) -> Result<(), DataError> {
    if *examined == limits.max_source_objects {
        return Err(InvalidInput::SourceObjectLimit.into());
    }
    *examined += 1;
    Ok(())
}

/// `max_source_objects` bounds enumeration for every operation.
/// `max_source_bytes` stands in for transfer, so it bounds only the objects
/// this request reads end to end. `DataRequest::spends_byte_budget` is the one
/// statement of that rule; this function only sums what it selects.
pub fn validate_inputs(
    files: &[InputFile],
    sources: &[DataSource],
    limits: &DataLimits,
    request: &DataRequest,
) -> Result<(), DataError> {
    if files.len() > limits.max_source_objects {
        return Err(InvalidInput::SourceObjectLimit.into());
    }
    let spending = sources
        .iter()
        .filter(|source| request.spends_byte_budget(source.format.expect("resolved input format")))
        .map(|source| (source.name.as_str(), source.format))
        .collect::<BTreeMap<_, _>>();
    let bytes = files.iter().try_fold(0_u64, |bytes, file| {
        let written_beside = match spending.get(file.source.as_str()) {
            None => return Some(bytes),
            // The rows of a SQLite file that a writer has not put into it yet.
            Some(Some(DataFormat::Sqlite)) => {
                fs::metadata(format!("{}-wal", file.uri)).map_or(0, |wal| wal.len())
            }
            Some(_) => 0,
        };
        bytes.checked_add(file.size)?.checked_add(written_beside)
    });
    if bytes.is_none_or(|bytes| bytes > limits.max_source_bytes) {
        return Err(InvalidInput::SourceByteLimit.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: String) -> DataSource {
        serde_json::from_value(serde_json::json!({"name": "orders", "path": path})).unwrap()
    }

    fn typed_source(name: &str, format: &str) -> DataSource {
        serde_json::from_value(
            serde_json::json!({"name": name, "path": format!("x.{format}"), "format": format}),
        )
        .unwrap()
    }

    fn input(source: &str, size: u64) -> InputFile {
        InputFile {
            source: source.into(),
            uri: format!("/tmp/{source}"),
            size,
            etag: None,
            version_id: None,
            modified: None,
        }
    }

    fn budget(bytes: u64) -> DataLimits {
        DataLimits {
            max_source_bytes: bytes,
            ..DataLimits::default()
        }
    }

    fn request(json: serde_json::Value) -> DataRequest {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn data_metadata_operations_ignore_object_size() {
        let sources = vec![
            typed_source("orders", "parquet"),
            typed_source("rows", "csv"),
        ];
        let files = vec![input("orders", 20), input("rows", 20)];
        for operation in ["tables", "describe"] {
            let request = request(serde_json::json!({"operation": operation, "args": {}}));
            assert!(validate_inputs(&files, &sources, &budget(10), &request).is_ok());
        }
        let explain = request(
            serde_json::json!({"operation": "query", "args": {"sql": "SELECT 1", "explain": true}}),
        );
        assert!(validate_inputs(&files, &sources, &budget(10), &explain).is_ok());
    }

    #[test]
    fn data_a_query_spends_the_budget_on_row_formats_only() {
        let sources = vec![
            typed_source("orders", "parquet"),
            typed_source("rows", "csv"),
        ];
        let query = request(
            serde_json::json!({"operation": "query", "args": {"sql": "SELECT count(*) FROM orders"}}),
        );
        // Arbitrary SQL may read statistics only, so a columnar object is not
        // refused for its size: that is what `count(*)` on a large input needs.
        assert!(validate_inputs(&[input("orders", 20)], &sources, &budget(10), &query).is_ok());
        let error =
            validate_inputs(&[input("rows", 20)], &sources, &budget(10), &query).unwrap_err();
        assert!(error.to_string().contains("max_source_bytes"));
    }

    #[test]
    fn data_reading_every_column_spends_the_budget_on_parquet_too() {
        let sources = vec![typed_source("orders", "parquet")];
        let files = vec![input("orders", 20)];
        // SUMMARIZE computes statistics for every column of every row, and an
        // unprojected preview selects every column: the object is read whole.
        for json in [
            serde_json::json!({"operation": "summary", "args": {"table": "orders"}}),
            serde_json::json!({"operation": "preview", "args": {"table": "orders"}}),
        ] {
            let error = validate_inputs(&files, &sources, &budget(10), &request(json))
                .expect_err("an operation that reads every column spends the budget");
            assert!(error.to_string().contains("max_source_bytes"));
        }
        // A projected preview reads the named column ranges only.
        let projected = request(
            serde_json::json!({"operation": "preview", "args": {"table": "orders", "columns": ["amount"]}}),
        );
        assert!(validate_inputs(&files, &sources, &budget(10), &projected).is_ok());
    }

    /// A writer puts its rows beside the file until SQLite moves them into it.
    #[test]
    fn data_the_rows_beside_a_sqlite_file_count_too() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shop.db");
        fs::write(&path, [0; 6]).unwrap();
        let sources = vec![typed_source("shop", "sqlite")];
        let files = vec![local_file("shop", &path).unwrap()];
        let query = serde_json::json!({"operation": "query", "args": {"sql": "SELECT 1"}});
        let fits = |bytes| {
            let query = request(query.clone());
            validate_inputs(&files, &sources, &budget(bytes), &query).is_ok()
        };
        assert!(fits(6) && !fits(5));
        fs::write(directory.path().join("shop.db-wal"), [0; 5]).unwrap();
        assert!(fits(11) && !fits(10));
    }

    #[test]
    fn data_object_count_stops_every_operation() {
        let sources = vec![typed_source("orders", "parquet")];
        let files = vec![input("orders", 1), input("orders", 1)];
        let limits = DataLimits {
            max_source_objects: 1,
            ..DataLimits::default()
        };
        for json in [
            serde_json::json!({"operation": "describe", "args": {"table": "orders"}}),
            serde_json::json!({"operation": "query", "args": {"sql": "SELECT 1"}}),
        ] {
            let error = validate_inputs(&files, &sources, &limits, &request(json)).unwrap_err();
            assert!(error.to_string().contains("max_source_objects"));
        }
    }

    #[test]
    fn data_local_input_errors_preserve_the_path() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing.csv");
        let error = local_file("orders", &missing).unwrap_err();
        assert!(error.to_string().contains(missing.to_str().unwrap()));
        assert!(
            std::error::Error::source(&error)
                .and_then(|error| error.downcast_ref::<std::io::Error>())
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn data_local_glob_errors_name_the_source_and_pattern() {
        let directory = tempfile::tempdir().unwrap();
        let pattern = directory
            .path()
            .join("missing-*.csv")
            .to_string_lossy()
            .into_owned();
        let error =
            resolve_local(&source(pattern.clone()), &DataLimits::default(), &mut 0).unwrap_err();
        assert!(error.to_string().contains("orders"));
        assert!(error.to_string().contains(&pattern));
    }

    #[test]
    fn data_local_object_limit_is_shared_by_every_source_of_the_request() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("a.csv");
        fs::write(&file, "amount\n1\n").unwrap();
        let limits = DataLimits {
            max_source_objects: 1,
            ..DataLimits::default()
        };
        let mut examined = 0;
        let found = resolve_local(
            &source(file.to_string_lossy().into_owned()),
            &limits,
            &mut examined,
        )
        .unwrap();
        assert_eq!((found.len(), examined), (1, 1));
        // A directory would fail as "not a regular file" if it were resolved.
        let error = resolve_local(
            &source(directory.path().to_string_lossy().into_owned()),
            &limits,
            &mut examined,
        )
        .unwrap_err();
        assert!(error.to_string().contains("max_source_objects"), "{error}");
        assert_eq!(examined, 1);
    }

    #[test]
    fn data_a_path_that_is_there_is_that_file_and_else_a_pattern() {
        let directory = tempfile::tempdir().unwrap();
        let at = |name: &str| directory.path().join(name).to_string_lossy().into_owned();
        let found = |name: &str| -> Vec<String> {
            let resolved = resolve_local(&source(at(name)), &DataLimits::default(), &mut 0);
            let name = |file: InputFile| file.uri.rsplit('/').next().unwrap().to_owned();
            resolved.unwrap().into_iter().map(name).collect()
        };
        for name in ["a1.csv", "ab.csv", "a[1].csv"] {
            fs::write(at(name), "amount\n1\n").unwrap();
        }
        assert_eq!(found("a[1].csv"), ["a[1].csv"]);
        assert_eq!(found("a?.csv"), ["a1.csv", "ab.csv"]);
        fs::write(at("a?.csv"), "amount\n1\n").unwrap();
        assert_eq!(found("a?.csv"), ["a?.csv"]);
        fs::remove_file(at("a[1].csv")).unwrap();
        assert_eq!(found("a[1].csv"), ["a1.csv"]);
    }

    /// The file system may take another case for the same name, and so does a
    /// path without a pattern.
    #[test]
    fn data_a_name_that_the_file_system_finds_is_that_file() {
        let directory = tempfile::tempdir().unwrap();
        let at = |name: &str| directory.path().join(name).to_string_lossy().into_owned();
        fs::write(at("Rep[1].csv"), "amount\n1\n").unwrap();
        let path = at("rep[1].csv");
        if Path::new(&path).exists() {
            let files = resolve_local(&source(path), &DataLimits::default(), &mut 0).unwrap();
            assert_eq!(files.len(), 1);
        }
    }

    /// The engine would open `../t[1].csv` for the first of these.
    #[test]
    fn data_a_backslash_beside_a_pattern_character_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        for (name, refused) in [("..\\t[1].csv", true), ("a\\b.csv", false)] {
            let path = directory.path().join(name);
            fs::write(&path, "amount\n1\n").unwrap();
            let file = local_file("orders", &path);
            let error = file.err().map(|error| error.to_string());
            assert_eq!(error.is_some(), refused, "{error:?}");
            assert!(error.is_none_or(|error| error.contains("a path with `\\`")));
        }
    }

    #[test]
    fn data_the_name_of_a_directory_is_no_pattern() {
        let directory = tempfile::tempdir().unwrap();
        let odd = directory.path().join("app [slug]");
        fs::create_dir(&odd).unwrap();
        fs::write(odd.join("a.csv"), "amount\n1\n").unwrap();
        for path in ["a.csv", "*.csv", "./[a].csv"] {
            let path = path_in(&odd, path).to_string_lossy().into_owned();
            let files = resolve_local(&source(path), &DataLimits::default(), &mut 0).unwrap();
            assert!(files[0].uri.ends_with("/app [slug]/a.csv"));
        }
        let absolute = "/elsewhere/[ab].csv";
        assert_eq!(path_in(&odd, absolute), Path::new(absolute));
    }
}
