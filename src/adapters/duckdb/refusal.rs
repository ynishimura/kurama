//! Why DuckDB refused a SELECT before it read a row, as a `SqlFault`.
//!
//! The engine's text can quote a cell, a path or a literal, so none of it
//! leaves here: the fault is rebuilt from the kind, the place and the name in
//! the structured error (`errors_as_json`), and from the parsed tree.
use super::sql;
use crate::domain::functions::close_names::closest_name;
use crate::domain::types::dataset::{PlainName, SqlFault, SqlFaultKind, SqlPosition};
use serde_json::Value;

/// A statement `json_serialize_sql` could not write as a tree.
pub(super) fn explain_parse(sql: &str, error: &Value) -> SqlFault {
    let kind = if error["error_subtype"] == "SYNTAX_ERROR" {
        SqlFaultKind::Syntax
    } else if error["error_type"] == "not implemented" {
        // It writes one SELECT and nothing else.
        SqlFaultKind::NotOneSelect
    } else {
        SqlFaultKind::Unexplained
    };
    SqlFault {
        kind,
        at: error_position(sql, error),
    }
}

/// A table reference of the tree that names none of `sources`.
pub(super) fn explain_reference(sql: &str, reference: &Value, sources: &[String]) -> SqlFault {
    let kind = if reference["type"] == "BASE_TABLE" {
        let table = reference["table_name"].as_str().unwrap_or_default();
        let closest = closest_name(table, sources.iter().map(String::as_str));
        SqlFaultKind::UnknownTable {
            name: written_name(&reference["qualified_name"]["path"]),
            closest: closest.and_then(|name| PlainName::of(&[name])),
        }
    } else {
        SqlFaultKind::Unexplained
    };
    SqlFault {
        kind,
        at: place(sql, &reference["query_location"]),
    }
}

/// A statement that parsed and names known tables, but did not bind.
pub(super) fn explain_binding(sql: &str, tree: &Value, error: &Value) -> SqlFault {
    // Another type can come from reading a source again: its place is one in
    // kurama's own CREATE VIEW.
    if !matches!(
        error["exception_type"].as_str(),
        Some("Binder" | "Catalog" | "Parser")
    ) {
        return SqlFault::unexplained();
    }
    let kind = if error["error_subtype"] == "COLUMN_NOT_FOUND" {
        SqlFaultKind::UnknownColumn {
            name: error["name"]
                .as_str()
                .and_then(|name| PlainName::of(&[name])),
            closest: closest_column(error),
        }
    } else {
        column_at(tree, error).map_or(SqlFaultKind::Unexplained, SqlFaultKind::RefusedColumn)
    };
    SqlFault {
        kind,
        at: error_position(sql, error),
    }
}

/// The engine joins its candidates with commas, which a header can hold as
/// well: a whole name is in quotes on the line of the message that lists them.
fn closest_column(error: &Value) -> Option<PlainName> {
    let (_, listed) = error["exception_message"].as_str()?.split_once('\n')?;
    let names = error["candidates"].as_str()?.split(',');
    let whole = names.filter(|name| listed.contains(&format!("\"{name}\"")));
    // One that two tables have comes with its table, which is no part of the
    // name the person meant.
    let parts: Vec<Vec<&str>> = whole.map(|name| name.split('.').collect()).collect();
    let columns = parts.iter().filter_map(|name| name.last().copied());
    let closest = closest_name(error["name"].as_str()?, columns)?;
    PlainName::of(parts.iter().find(|name| name.last() == Some(&closest))?)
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
