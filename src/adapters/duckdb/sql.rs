//! Pure DuckDB statement generation and scoped table-reference validation.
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

/// The view `name` that a source is queried as, over its `files`.
pub(super) fn view_sql(name: &str, source: &DataSource, files: &[&InputFile]) -> String {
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
    };
    format!(
        "CREATE VIEW {} AS SELECT * FROM {reader}([{paths}], {})",
        sql_identifier(name),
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
/// begins a comment, how dates and timestamps are written, and how many columns
/// have them. A column that the source gives another type does not count.
pub(super) fn sniff_sql(source: &DataSource, file: &InputFile) -> String {
    let is_date = |name: &str| ["DATE", "TIMESTAMP"].contains(&name.to_ascii_uppercase().as_str());
    let typed = source.types.iter().filter(|(_, name)| !is_date(name));
    let typed: Vec<_> = typed.map(|(column, _)| sql_string(column)).collect();
    let typed = typed.join(",");
    let count = |name: &str| {
        format!(
            "len(list_filter(Columns, lambda c: c.type='{name}' AND NOT list_contains([{typed}]::VARCHAR[], c.name)))"
        )
    };
    format!(
        "SELECT SkipRows,Comment,DateFormat,{},TimestampFormat,{} FROM sniff_csv({},{})",
        count("DATE"),
        count("TIMESTAMP"),
        path_sql(file),
        csv_options(source).join(",")
    )
}

pub(super) fn query_sql(request: &DataRequest, sources: &[DataSource]) -> String {
    match request {
        DataRequest::Tables(_) => {
            let names = sources.iter().flat_map(DataSource::names);
            let names: Vec<_> = names
                .map(|name| format!("({})", sql_string(name)))
                .collect();
            format!(
                "SELECT name FROM (VALUES {}) t(name) ORDER BY name",
                names.join(",")
            )
        }
        DataRequest::Describe(args) => format!(
            "DESCRIBE {}",
            sql_identifier(args.table.as_deref().expect("validated table"))
        ),
        DataRequest::Preview(args) => format!(
            "SELECT {} FROM {}",
            if args.columns.is_empty() {
                "*".into()
            } else {
                args.columns
                    .iter()
                    .map(|c| sql_identifier(c))
                    .collect::<Vec<_>>()
                    .join(",")
            },
            sql_identifier(args.table.as_deref().expect("validated table"))
        ),
        DataRequest::Summary(args) => format!(
            "SUMMARIZE {}",
            sql_identifier(args.table.as_deref().expect("validated table"))
        ),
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

/// Whether a serialized statement reads the table `name`. A CTE that takes its
/// name counts too.
pub(super) fn reads_table(statement: &Value, name: &str) -> bool {
    let mut reads = false;
    visit_nodes(statement, &mut |node| {
        reads |= node["type"] == "BASE_TABLE"
            && node["table_name"]
                .as_str()
                .is_some_and(|table| table.eq_ignore_ascii_case(name));
    });
    reads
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
/// tables, CTEs and row generators, when there is one. Names are compared as
/// the engine does, which folds the case of ASCII letters only.
///
/// CTE declarations become visible in order, only inside their declaring node.
/// A recursive CTE exposes its own name to the recursive right branch only.
pub(super) fn check_tables<'a>(
    value: &'a Value,
    registered: &BTreeSet<String>,
) -> Result<(), &'a Value> {
    check_scope(value, registered, &BTreeSet::new())
}

fn check_scope<'a>(
    value: &'a Value,
    registered: &BTreeSet<String>,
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

fn allowed_reference(
    value: &Value,
    registered: &BTreeSet<String>,
    ctes: &BTreeSet<String>,
) -> bool {
    // DuckDB serializes both alias and sample on table references. Expression
    // and query nodes have at most one. New reference kinds fail closed.
    if value.get("alias").is_none() || value.get("sample").is_none() {
        return true;
    }
    match value["type"].as_str() {
        Some("BASE_TABLE") => {
            let Some(name) = value["table_name"].as_str() else {
                return false;
            };
            let name = name.to_ascii_lowercase();
            let schema = value["schema_name"].as_str().unwrap_or("");
            // DuckDB never resolves a schema-qualified name to a CTE. Keep
            // registered views separate so a CTE cannot authorize main.system_view.
            let visible = if schema.is_empty() {
                registered.contains(&name) || ctes.contains(&name)
            } else {
                schema.eq_ignore_ascii_case("main") && registered.contains(&name)
            };
            visible && value["catalog_name"].as_str().is_none_or(str::is_empty)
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
            view_sql(&source.name, &source, &[&file]),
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
        assert_eq!(check_tables(&unknown, &BTreeSet::new()), Err(&unknown));
        assert!(
            check_tables(
                &json!({"type":"EMPTY", "alias":"", "sample":null}),
                &BTreeSet::new()
            )
            .is_ok()
        );
    }
}
