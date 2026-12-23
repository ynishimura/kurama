//! Why DuckDB refused a SELECT before it read a row, as a `SqlFault`.
//!
//! The engine's text can quote a cell, a path or a literal, so none of it
//! leaves here: the fault is rebuilt from the kind, the place and the name in
//! the structured error (`errors_as_json`), and from the parsed tree.
use super::sql;
use crate::domain::functions::close_names::closest_name;
use crate::domain::types::dataset::{SqlFault, SqlFaultKind, SqlPosition};
use serde_json::Value;

/// A column of a source: the name of the source, then its own.
pub(super) type SourceColumn = (String, String);

/// The error in an engine text such as `Binder Error: {...}`.
pub(super) fn parse_error(text: &str) -> Value {
    text.find('{')
        .and_then(|start| serde_json::from_str(&text[start..]).ok())
        .unwrap_or_default()
}

/// A statement `json_serialize_sql` could not write as a tree.
pub(super) fn explain_parse(sql: &str, error: &Value) -> SqlFault {
    let kind = match error["error_type"].as_str() {
        Some("parser") => SqlFaultKind::Syntax {
            near: error_words(sql, error).map(|word| word.trim_matches('"').to_owned()),
        },
        // It writes a SELECT and nothing else.
        Some("not implemented") => SqlFaultKind::NotSelect,
        _ => SqlFaultKind::Unexplained,
    };
    SqlFault {
        kind,
        at: error_position(sql, error),
    }
}

/// A table reference of the tree that names none of `sources`.
pub(super) fn explain_reference(sql: &str, reference: &Value, sources: &[String]) -> SqlFault {
    let at = place(sql, &reference["query_location"]);
    let kind = if reference["type"] == "BASE_TABLE" {
        let length = reference["query_location_length"].as_u64();
        let written = at
            .zip(length)
            .and_then(|(at, length)| words(sql, at.offset, length as usize));
        let parts = reference["qualified_name"]["path"].as_array();
        SqlFaultKind::UnknownTable {
            name: written.and(parts).map(|parts| {
                let parts: Vec<_> = parts.iter().filter_map(Value::as_str).collect();
                parts.join(".")
            }),
            closest: closest_source(reference, sources),
        }
    } else {
        SqlFaultKind::Unexplained
    };
    SqlFault { kind, at }
}

/// The only source there is, or the one with a name close to the reference's.
fn closest_source(reference: &Value, sources: &[String]) -> Option<String> {
    if let [only] = sources {
        return Some(only.clone());
    }
    closest_name(
        reference["table_name"].as_str()?,
        sources.iter().map(String::as_str),
    )
    .map(Into::into)
}

/// A statement that parsed and names known tables, but did not bind.
pub(super) fn explain_binding(
    sql: &str,
    tree: &Value,
    error: &Value,
    columns: &[SourceColumn],
) -> SqlFault {
    SqlFault {
        kind: missing_column(error).map_or(SqlFaultKind::Unexplained, |name| {
            explain_column(name, tree, columns)
        }),
        at: error_position(sql, error),
    }
}

/// The column the engine did not find. It gives the name on its own for a
/// bare column, and only inside its sentence for one behind an alias:
/// `Values list "o" does not have a column named "amout"`.
fn missing_column(error: &Value) -> Option<String> {
    if error["error_subtype"] == "COLUMN_NOT_FOUND" {
        return error["name"].as_str().map(Into::into);
    }
    let (_, name) = error["exception_message"]
        .as_str()?
        .split_once(" does not have a column named \"")?;
    Some(name.strip_suffix('"')?.replace("\"\"", "\""))
}

fn explain_column(name: String, tree: &Value, columns: &[SourceColumn]) -> SqlFaultKind {
    // The engine folds the case of ASCII letters only.
    let same = |(_, column): &&SourceColumn| column.eq_ignore_ascii_case(&name);
    if let Some((source, _)) = columns.iter().find(same) {
        return SqlFaultKind::ColumnElsewhere {
            source: source.clone(),
            name,
        };
    }
    let read = sql::referenced_tables(tree);
    let readable = columns
        .iter()
        .filter(|(source, _)| read.contains(&source.to_ascii_lowercase()))
        .map(|(_, column)| column.as_str());
    SqlFaultKind::UnknownColumn {
        closest: closest_name(&name, readable).map(Into::into),
        name,
    }
}

fn error_position(sql: &str, error: &Value) -> Option<SqlPosition> {
    let position: Value = serde_json::from_str(error["position"].as_str()?).ok()?;
    place(sql, &position)
}

fn place(sql: &str, offset: &Value) -> Option<SqlPosition> {
    SqlPosition::of(sql, usize::try_from(offset.as_u64()?).ok()?)
}

fn error_words<'a>(sql: &'a str, error: &Value) -> Option<&'a str> {
    let (start, length) = serde_json::from_str(error["location"].as_str()?).ok()?;
    words(sql, start, length)
}

/// What the statement says there, unless a literal is part of it.
fn words(sql: &str, start: usize, length: usize) -> Option<&str> {
    sql.get(start..)?
        .get(..length)
        .filter(|words| !words.is_empty() && !words.contains(['\'', '$']))
}
