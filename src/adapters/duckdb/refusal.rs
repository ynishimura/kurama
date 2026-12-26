//! Why DuckDB refused a SELECT before it read a row, as a `SqlFault`.
//!
//! The engine's text can quote a cell, a path or a literal, so none of it
//! leaves here: the fault is rebuilt from the kind, the place and the name in
//! the structured error (`errors_as_json`), and from the parsed tree.
use super::connection::Connection;
use super::{result, sql};
use crate::domain::functions::close_names::closest_name;
use crate::domain::types::dataset::{
    DataError, DataLimits, SqlFault, SqlFaultKind, SqlPosition, sql_string,
};
use crate::domain::types::{CellValue, NameList, PlainName, TableName};
use serde_json::Value;

/// A statement `json_serialize_sql` could not write as a tree.
pub(super) fn explain_parse(sql: &str, error: &Value, tables: &[TableName]) -> SqlFault {
    let kind = if error["error_subtype"] == "SYNTAX_ERROR" {
        SqlFaultKind::Syntax
    } else if error["error_type"] == "not implemented" {
        // It writes one SELECT and nothing else.
        SqlFaultKind::NotOneSelect
    } else {
        SqlFaultKind::Unexplained
    };
    // Each in quotes, which a name such as `orders-2026` needs.
    let known = match kind {
        SqlFaultKind::Syntax => NameList::of(tables.iter().map(TableName::plain)),
        _ => None,
    };
    SqlFault {
        kind,
        at: error_position(sql, error),
        known,
    }
}

/// A table reference of the tree that names none of `tables`.
pub(super) fn explain_reference(sql: &str, reference: &Value, tables: &[TableName]) -> SqlFault {
    let at = place(sql, &reference["query_location"]);
    if reference["type"] != "BASE_TABLE" {
        return SqlFault {
            at,
            ..SqlFault::unexplained()
        };
    }
    let table = reference["table_name"].as_str().unwrap_or_default();
    let written = written_name(&reference["qualified_name"]["path"]);
    SqlFault::unknown_table(table, written, at, tables)
}

/// A statement that parsed and reads the known `tables`, but did not bind. The columns
/// `mixed` hold values of several types, which are text here.
pub(super) fn explain_binding(
    connection: &Connection,
    sql: &str,
    tree: &Value,
    tables: &[TableName],
    mixed: &[Option<PlainName>],
    error: &Value,
) -> SqlFault {
    // Another type can come from reading a source again: its place is one in
    // kurama's own CREATE VIEW.
    if !matches!(
        error["exception_type"].as_str(),
        Some("Binder" | "Catalog" | "Parser")
    ) {
        return SqlFault::unexplained();
    }
    let columns: Vec<_> = tables
        .iter()
        .flat_map(|table| {
            let of_table = columns_of(connection, table).unwrap_or_default();
            of_table.into_iter().map(move |column| (table, column))
        })
        .collect();
    let kind = if error["error_subtype"] == "COLUMN_NOT_FOUND" {
        SqlFaultKind::UnknownColumn {
            name: error["name"]
                .as_str()
                .and_then(|name| PlainName::of(&[name])),
            closest: closest_column(error, &columns),
        }
    } else {
        column_at(tree, error).map_or(SqlFaultKind::Unexplained, SqlFaultKind::RefusedColumn)
    };
    let at = error_position(sql, error);
    // A name that is unknown or in a place where it cannot be is no matter of types.
    let is_of_types = kind == SqlFaultKind::Unexplained
        && !matches!(
            error["error_subtype"].as_str(),
            Some("MISSING_ENTRY" | "UNSUPPORTED")
        );
    if is_of_types && let Some(fault) = mixed_types(at, mixed) {
        return fault;
    }
    let names = columns.iter().map(|(table, column)| match tables {
        [_] => PlainName::of(&[column]),
        _ => PlainName::of(&[table.parts(), vec![column]].concat()),
    });
    let known = match kind {
        SqlFaultKind::Unexplained => None,
        _ => NameList::of(names),
    };
    SqlFault { kind, at, known }
}

/// `error` of a statement that was bound and failed over a value, where it reads the
/// columns `mixed`.
pub(super) fn explain_types(error: DataError, mixed: &[Option<PlainName>]) -> DataError {
    match (&error, mixed_types(None, mixed)) {
        (DataError::Refused(_), Some(fault)) => fault.into(),
        _ => error,
    }
}

fn mixed_types(at: Option<SqlPosition>, mixed: &[Option<PlainName>]) -> Option<SqlFault> {
    Some(SqlFault {
        kind: SqlFaultKind::MixedTypes,
        at,
        known: Some(NameList::of(mixed.iter().cloned())?),
    })
}

/// The first of the columns `wanted` in a preview that `table` does not have.
pub(super) fn explain_preview(
    connection: &Connection,
    table: &TableName,
    wanted: &[String],
) -> Option<SqlFault> {
    let columns = columns_of(connection, table)?;
    let has = |name: &&String| columns.iter().any(|known| known.eq_ignore_ascii_case(name));
    let missing = wanted.iter().find(|name| !has(name))?;
    let closest = closest_name(missing, columns.iter().map(String::as_str));
    Some(SqlFault {
        kind: SqlFaultKind::UnknownColumn {
            name: PlainName::of(&[missing]),
            closest: closest.and_then(|name| PlainName::of(&[name])),
        },
        at: None,
        known: NameList::of(columns.iter().map(|name| PlainName::of(&[name]))),
    })
}

/// From the catalog, which has them since the view was created: DESCRIBE opens
/// the files again. The engine has views of its own, such as `columns`.
fn columns_of(connection: &Connection, table: &TableName) -> Option<Vec<String>> {
    let question = format!(
        "SELECT column_name FROM duckdb_columns() WHERE schema_name = {} AND table_name = {} AND NOT internal ORDER BY column_index",
        sql_string(table.sqlite_file.as_deref().unwrap_or("main")),
        sql_string(&table.name)
    );
    let rows = result::collect_complete(connection, &question, &DataLimits::default()).ok()?;
    let name = |row: &Vec<CellValue>| row.first()?.as_str().map(str::to_owned);
    rows.iter().map(name).collect()
}

/// The engine joins its candidates with commas, which a header can hold as
/// well: a whole name is in quotes on the line of the message that lists them.
fn closest_column(error: &Value, columns: &[(&TableName, String)]) -> Option<PlainName> {
    let (_, listed) = error["exception_message"].as_str()?.split_once('\n')?;
    let names = error["candidates"].as_str()?.split(',');
    let whole = names.filter(|name| listed.contains(&format!("\"{name}\"")));
    let parts: Vec<Vec<&str>> = whole.filter_map(|name| name_parts(name, columns)).collect();
    let columns = parts.iter().filter_map(|name| name.last().copied());
    let closest = closest_name(error["name"].as_str()?, columns)?;
    PlainName::of(parts.iter().find(|name| name.last() == Some(&closest))?)
}

/// A column that two tables have comes with its table, which is no part of the
/// name the person meant. A header and a file name can have a dot too, so the
/// columns that are read say where the name of one begins; that of a CTE is
/// not among them.
fn name_parts<'a>(name: &'a str, columns: &[(&TableName, String)]) -> Option<Vec<&'a str>> {
    let before = columns
        .iter()
        .filter_map(|(_, column)| name.strip_suffix(column.as_str()));
    let table = before.filter(|table| table.is_empty() || table.ends_with('.'));
    match table.min_by_key(|table| table.len()) {
        Some(table) if !table.is_empty() => {
            Some(vec![&table[..table.len() - 1], &name[table.len()..]])
        }
        None if name.contains('.') => None,
        _ => Some(vec![name]),
    }
}

/// The column the statement has at the place of the error, which is all the
/// engine says of one that is missing behind an alias, ambiguous or not grouped.
fn column_at(tree: &Value, error: &Value) -> Option<PlainName> {
    let mut name = None;
    sql::visit_nodes(tree, &mut |node| {
        let (start, length) = (&node["query_location"], &node["query_location_length"]);
        if node["class"] == "COLUMN_REF" && error["location"] == format!("[{start},{length}]") {
            name = written_name(&node["column_names"]);
        }
    });
    name
}

fn written_name(parts: &Value) -> Option<PlainName> {
    let parts: Vec<_> = parts.as_array()?.iter().filter_map(Value::as_str).collect();
    PlainName::of(&parts)
}

fn error_position(sql: &str, error: &Value) -> Option<SqlPosition> {
    let position: Value = serde_json::from_str(error["position"].as_str()?).ok()?;
    place(sql, &position)
}

fn place(sql: &str, offset: &Value) -> Option<SqlPosition> {
    SqlPosition::of(sql, usize::try_from(offset.as_u64()?).ok()?)
}
