//! Pure DuckDB statement generation and scoped table-reference validation.
use crate::domain::types::TableName;
use crate::domain::types::dataset::{
    DataFormat, DataRequest, DataSource, InputFile, sql_identifier, sql_string,
};
use serde_json::Value;
use std::collections::BTreeSet;

/// `file` as the engine finds that one: it reads each path as a pattern, in
/// which a class of one character is that character.
pub(super) fn path_sql(file: &InputFile) -> String {
    let mut pattern = String::new();
    for character in file.uri.chars() {
        match character {
            '*' | '?' | '[' => pattern.extend(['[', character, ']']),
            _ => pattern.push(character),
        }
    }
    sql_string(&pattern)
}

/// The view `table` that a source is queried as, over its `files`.
pub(super) fn view_sql(table: &TableName, source: &DataSource, files: &[&InputFile]) -> String {
    let paths = files.iter().map(|file| path_sql(file));
    let paths = paths.collect::<Vec<_>>().join(",");
    let mut options = vec![
        format!("union_by_name={}", source.union_by_name),
        format!("hive_partitioning={}", source.hive_partitioning),
    ];
    let reader = match source.format.expect("resolved input format") {
        DataFormat::Parquet => "read_parquet",
        DataFormat::Jsonl => {
            options.push("ignore_errors=false".into());
            "read_ndjson_auto"
        }
        DataFormat::Csv => {
            options.extend(csv_options(source));
            if !source.types.is_empty() {
                options.push(format!(
                    "types={{{}}}",
                    source
                        .types
                        .iter()
                        .map(|(k, v)| format!("{}:{}", sql_string(k), sql_string(v)))
                        .collect::<Vec<_>>()
                        .join(",")
                ));
            }
            "read_csv"
        }
        DataFormat::Sqlite => unreachable!("`sqlite_tables` copies its tables"),
    };
    format!(
        "CREATE VIEW {} AS SELECT * FROM {reader}([{paths}], {})",
        table.sql(),
        options.join(",")
    )
}

/// How the lines of a CSV source are read. The types of its columns are not
/// here: they do not change which lines are read, and `sniff_csv` refuses one of
/// a column that only another file has.
fn csv_options(source: &DataSource) -> Vec<String> {
    let mut options = vec!["ignore_errors=false".to_owned()];
    if let Some(header) = source.header {
        options.push(format!("header={header}"));
    }
    for (key, value) in [
        ("delim", &source.delimiter),
        ("comment", &source.comment),
        ("dateformat", &source.date_format),
        ("timestampformat", &source.timestamp_format),
    ] {
        if let Some(value) = value {
            options.push(format!("{key}={}", sql_string(value)));
        }
    }
    options
}

/// How a CSV `file` is read: how many leading lines are not, the character that
/// begins a comment, how dates and timestamps are written, and which columns have
/// them, as JSON.
pub(super) fn sniff_sql(source: &DataSource, file: &InputFile) -> String {
    let columns = |kind: &str| {
        format!(
            "to_json(list_transform(list_filter(Columns, lambda c: c.type='{kind}'), lambda c: c.name))::VARCHAR"
        )
    };
    format!(
        "SELECT SkipRows,Comment,DateFormat,{},TimestampFormat,{} FROM sniff_csv({},{})",
        columns("DATE"),
        columns("TIMESTAMP"),
        path_sql(file),
        csv_options(source).join(",")
    )
}

/// The statement of `request`. `table` is the one it describes, previews or sums up,
/// and `tables` are all there are.
pub(super) fn query_sql(
    request: &DataRequest,
    table: Option<&TableName>,
    tables: &[TableName],
) -> String {
    let table = || table.expect("a selected table").sql();
    match request {
        DataRequest::Tables(_) => {
            let names = tables.iter().map(|table| sql_string(&table.to_string()));
            let names: Vec<_> = names.map(|name| format!("({name})")).collect();
            // A SQLite file can be without a table.
            let names = if names.is_empty() {
                "SELECT ''::VARCHAR WHERE false".to_owned()
            } else {
                format!("VALUES {}", names.join(","))
            };
            format!("SELECT name FROM ({names}) t(name) ORDER BY name")
        }
        DataRequest::Describe(_) => format!("DESCRIBE {}", table()),
        // From the catalog: DESCRIBE opens the files again.
        DataRequest::Columns(_) => "SELECT schema_name, table_name, column_name, data_type \
             FROM duckdb_columns() WHERE NOT internal ORDER BY schema_name, table_name, column_index"
            .into(),
        DataRequest::Preview(args) => {
            let columns: Vec<_> = args.columns.iter().map(|c| sql_identifier(c)).collect();
            let columns = if columns.is_empty() {
                "*".into()
            } else {
                columns.join(",")
            };
            format!("SELECT {columns} FROM {}", table())
        }
        DataRequest::Summary(_) => format!("SUMMARIZE {}", table()),
        DataRequest::Query(args) => {
            let sql = args.sql.as_deref().expect("validated inline or file SQL");
            if args.explain {
                format!("EXPLAIN {sql}")
            } else {
                sql.into()
            }
        }
    }
}

/// The column names a serialized statement references, ordered and unique.
///
/// A qualified reference keeps only its last part: `t.amount` is the column
/// `amount`. `SELECT *` references no column by name and yields nothing, which
/// is what "as far as the parser shows" means.
pub(super) fn referenced_columns(statement: &Value) -> Vec<String> {
    let mut names = BTreeSet::new();
    visit_nodes(statement, &mut |node| {
        if node["class"] == "COLUMN_REF"
            && let Some(name) = node["column_names"]
                .as_array()
                .and_then(|parts| parts.last())
        {
            names.extend(name.as_str().map(str::to_owned));
        }
    });
    names.into_iter().collect()
}

/// Whether a serialized statement reads `table`. A CTE that takes the name of a file
/// counts too.
pub(super) fn reads_table(statement: &Value, table: &TableName) -> bool {
    let mut reads = false;
    visit_nodes(statement, &mut |node| {
        reads |= node["type"] == "BASE_TABLE" && is_named(node, table);
    });
    reads
}

/// Whether the table reference `node` names `table`.
fn is_named(node: &Value, table: &TableName) -> bool {
    let part = |key: &str| node[key].as_str().unwrap_or_default();
    part("catalog_name").is_empty() && table.is_written(part("schema_name"), part("table_name"))
}

pub(super) fn visit_nodes(value: &Value, visit: &mut impl FnMut(&Value)) {
    visit(value);
    match value {
        Value::Object(map) => map.values().for_each(|child| visit_nodes(child, visit)),
        Value::Array(array) => array.iter().for_each(|child| visit_nodes(child, visit)),
        _ => {}
    }
}

/// The first part of the tree that reads something other than `registered`
/// tables, CTEs and row generators, when there is one.
///
/// CTE declarations become visible in order, only inside their declaring node.
/// A recursive CTE exposes its own name to the recursive right branch only.
pub(super) fn check_tables<'a>(
    value: &'a Value,
    registered: &[TableName],
) -> Result<(), &'a Value> {
    check_scope(value, registered, &BTreeSet::new())
}

fn check_scope<'a>(
    value: &'a Value,
    registered: &[TableName],
    ctes: &BTreeSet<String>,
) -> Result<(), &'a Value> {
    let mut scope = ctes.clone();
    if let Some(entries) = value
        .get("cte_map")
        .and_then(|map| map.get("map"))
        .and_then(Value::as_array)
    {
        for entry in entries {
            check_scope(&entry["value"], registered, &scope)?;
            let name = entry["key"].as_str().ok_or(entry)?;
            scope.insert(name.to_ascii_lowercase());
        }
    }
    if !allowed_reference(value, registered, &scope) {
        return Err(value);
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map.iter().filter(|(key, _)| key.as_str() != "cte_map") {
                if value["type"] == "RECURSIVE_CTE_NODE" && key == "right" {
                    let name = value["cte_name"].as_str().ok_or(value)?;
                    let mut recursive = scope.clone();
                    recursive.insert(name.to_ascii_lowercase());
                    check_scope(child, registered, &recursive)?;
                } else {
                    check_scope(child, registered, &scope)?;
                }
            }
            Ok(())
        }
        Value::Array(array) => array
            .iter()
            .try_for_each(|child| check_scope(child, registered, &scope)),
        _ => Ok(()),
    }
}

fn allowed_reference(value: &Value, registered: &[TableName], ctes: &BTreeSet<String>) -> bool {
    // DuckDB serializes both alias and sample on table references. Expression
    // and query nodes have at most one. New reference kinds fail closed.
    if value.get("alias").is_none() || value.get("sample").is_none() {
        return true;
    }
    match value["type"].as_str() {
        Some("BASE_TABLE") => {
            // DuckDB never resolves a qualified name to a CTE. Keep registered
            // tables separate so a CTE cannot authorize main.system_view.
            let is_cte = value["table_name"].as_str().is_some_and(|name| {
                let is_bare = |key: &str| value[key].as_str().is_none_or(str::is_empty);
                is_bare("schema_name")
                    && is_bare("catalog_name")
                    && ctes.contains(&name.to_ascii_lowercase())
            });
            is_cte || registered.iter().any(|table| is_named(value, table))
        }
        Some("TABLE_FUNCTION") => matches!(
            value["function"]["function_name"].as_str(),
            Some("range" | "generate_series" | "unnest")
        ),
        Some("SUBQUERY" | "JOIN" | "EXPRESSION_LIST" | "EMPTY" | "PIVOT") => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn data_sql_csv_options_keep_literals_and_identifiers_separate() {
        let source: DataSource = serde_json::from_value(json!({
            "name":"a\"b", "path":"rows.csv", "format":"csv", "header":false,
            "delimiter":"'", "date_format":"%d/%m/%Y", "timestamp_format":"%Y-%m-%d %H:%M:%S",
            "types":{"amount":"DECIMAL(18,2)"}, "union_by_name":true, "hive_partitioning":true
        }))
        .unwrap();
        let file = InputFile {
            source: source.name.clone(),
            uri: "/tmp/it's.csv".into(),
            size: 1,
            etag: None,
            version_id: None,
            modified: None,
        };
        assert_eq!(
            view_sql(&source.table_names()[0], &source, &[&file]),
            "CREATE VIEW \"a\"\"b\" AS SELECT * FROM read_csv(['/tmp/it''s.csv'], union_by_name=true,hive_partitioning=true,ignore_errors=false,header=false,delim='''',dateformat='%d/%m/%Y',timestampformat='%Y-%m-%d %H:%M:%S',types={'amount':'DECIMAL(18,2)'})"
        );
    }

    #[test]
    fn data_sql_referenced_columns_drop_qualifiers_and_repeats() {
        let statement = json!({"select_list": [
            {"class": "COLUMN_REF", "column_names": ["o", "amount"]},
            {"class": "COLUMN_REF", "column_names": ["amount"]},
            {"class": "FUNCTION", "children": [
                {"class": "COLUMN_REF", "column_names": ["main", "o", "body_text"]}
            ]},
            {"class": "CONSTANT", "column_names": ["not_a_reference"]}
        ]});
        assert_eq!(referenced_columns(&statement), ["amount", "body_text"]);
    }

    #[test]
    fn data_sql_unknown_table_reference_kind_fails_closed() {
        let unknown = json!({"type":"FUTURE_REF", "alias":"", "sample":null});
        assert_eq!(check_tables(&unknown, &[]), Err(&unknown));
        assert!(check_tables(&json!({"type":"EMPTY", "alias":"", "sample":null}), &[]).is_ok());
    }
}
