//! What the pinned engine gives for a statement it refuses, and what kurama
//! says about it. `^` marks the place in each statement.

use super::connection::Connection;
use crate::domain::types::dataset::{DataError, sql_string};
use std::sync::Arc;

const SOURCES: [&str; 3] = ["orders", "customers", "Übersicht"];
const GENERAL: &str =
    "SQL must be one read-only SELECT; check syntax and column names with --describe";

fn shop() -> Connection {
    let shop = Connection::open(&[("threads", "1".into())], Arc::default()).unwrap();
    for (name, columns) in SOURCES.into_iter().zip([
        "1 AS id, 20 AS amount, 'SYNTHETIC' AS note, 0 AS \"lat,lng\"",
        "1 AS id, 'East' AS region",
        "1 AS \"Größe\"",
    ]) {
        let view = format!("CREATE VIEW \"{name}\" AS SELECT {columns}");
        shop.execute(&view, "source schema").unwrap();
    }
    shop
}

fn select(shop: &Connection, sql: &str, sources: &[&str]) -> Result<(), DataError> {
    let sources: Vec<_> = sources.iter().map(|&name| name.into()).collect();
    let tree = shop.parse_select(sql, &sources)?;
    shop.bind_select(sql, &tree)
}

/// The message without its place, which is where `^` is in `marked`.
fn refuse(shop: &Connection, marked: &str) -> String {
    let sql = marked.replace('^', "");
    let error = select(shop, &sql, &SOURCES).unwrap_err();
    let DataError::Sql(fault) = error else {
        panic!("{marked}: {error}");
    };
    assert_eq!(fault.at.map(|at| at.offset), marked.find('^'), "{marked}");
    fault.kind.to_string()
}

#[test]
fn data_refusal_names_the_unknown_column_and_the_closest_one() {
    let shop = shop();
    for (sql, name, closest) in [
        ("SELECT ^amout FROM orders", "amout", Some("amount")),
        (
            "SELECT '日本語',\n ^AMOUT FROM orders",
            "AMOUT",
            Some("amount"),
        ),
        ("SELECT ^grÖße FROM \"Übersicht\"", "grÖße", Some("Größe")),
        // Only `customers` has one.
        ("SELECT ^region FROM orders", "region", None),
        // The engine offers `note`, and one header as `lat` and `lng`.
        ("SELECT ^n FROM orders", "n", None),
        ("SELECT ^latt FROM orders", "latt", None),
        ("SELECT ^lat FROM orders", "lat", None),
        // Both have an `id`, so the engine offers it with its table.
        (
            "SELECT ^idd FROM orders, customers",
            "idd",
            Some("customers.id"),
        ),
    ] {
        let guess = closest.map_or(String::new(), |name| format!("; did you mean \"{name}\"?"));
        let expected = format!("no column \"{name}\" here{guess}");
        assert_eq!(refuse(&shop, sql), expected, "{sql}");
    }
    let signed = "SELECT ^\"x?X-Amz-Signature=SYNTHETIC\" FROM orders";
    assert_eq!(refuse(&shop, signed), "no such column here");
}

/// Behind an alias the engine says only where the column is.
#[test]
fn data_refusal_names_a_column_the_engine_refuses_where_it_stands() {
    let shop = shop();
    for (sql, name) in [
        ("SELECT '日本語', ^o.AMOUT FROM orders o", "o.AMOUT"),
        ("WITH t AS (FROM orders) SELECT max(^t.idd) FROM t", "t.idd"),
        ("SELECT ^id FROM orders, customers", "id"),
        (
            "SELECT ^o.note, count(*) FROM orders o GROUP BY o.id",
            "o.note",
        ),
    ] {
        let expected =
            format!("the column \"{name}\" cannot be used here; check it with --describe");
        assert_eq!(refuse(&shop, sql), expected, "{sql}");
    }
    assert_eq!(refuse(&shop, "SELECT ^o.\"a\nb\" FROM orders o"), GENERAL);
}

#[test]
fn data_refusal_names_the_unknown_table_and_the_closest_one() {
    let shop = shop();
    for (table, expected) in [
        (
            "custmers",
            "table \"custmers\" in the sources; did you mean \"customers\"?",
        ),
        (
            "main.Ordrs",
            "table \"main.Ordrs\" in the sources; did you mean \"orders\"?",
        ),
        // The engine folds the case of ASCII letters only.
        (
            "\"übersicht\"",
            "table \"übersicht\" in the sources; did you mean \"Übersicht\"?",
        ),
        ("duckdb_views", "table \"duckdb_views\" in the sources"),
        (
            "'s3://bucket/key?signature=SYNTHETIC'",
            "such table in the sources",
        ),
        (
            "\"https://user:SYNTHETIC@host/x\"",
            "such table in the sources",
        ),
    ] {
        let sql = format!("SELECT * FROM orders o, ^{table} t");
        assert_eq!(refuse(&shop, &sql), format!("no {expected}"));
    }
}

/// A syntax error is often a literal, which can be a secret: only its place
/// is given.
#[test]
fn data_refusal_says_where_the_syntax_is_wrong() {
    let shop = shop();
    for sql in [
        "SELECT amount\nFORM ^orders",
        "SELECT 'x'SYNTHETIC^'y' FROM orders",
        "SELECT 1 ^4111111111111111",
        "SELECT ^'SYNTHETIC",
    ] {
        assert_eq!(refuse(&shop, sql), "syntax error in the statement", "{sql}");
    }
}

#[test]
fn data_refusal_says_what_runs_for_a_statement_that_is_not_one_select() {
    let shop = shop();
    for sql in [
        "DELETE FROM orders",
        "COPY orders TO 'SYNTHETIC.csv'",
        "SELECT 1; DROP VIEW orders",
        "SELECT * FROM (PIVOT orders ON note USING sum(amount))",
    ] {
        let expected =
            "only one read-only SELECT runs here; a PIVOT in it must list its values with IN";
        assert_eq!(refuse(&shop, sql), expected, "{sql}");
    }
    let listed = "SELECT * FROM (PIVOT orders ON note IN ('x') USING sum(amount))";
    select(&shop, listed, &["orders"]).unwrap();
}

#[test]
fn data_refusal_keeps_the_general_message_for_any_other_reason() {
    let shop = shop();
    // Past the depth the engine parses.
    let deep = format!("SELECT {}1", "1+".repeat(1500));
    for sql in [
        "",
        deep.as_str(),
        "SELECT 1; SELECT 2",
        "SELECT note.x FROM orders",
        "SELECT * FROM (DESCRIBE orders)",
        "SELECT * FROM ^read_csv('SYNTHETIC.csv')",
        "SELECT id FROM orders ORDER BY ^4111111111111111",
        "SELECT ^nope('SYNTHETIC') FROM orders",
        // The place is the operation, which starts at the column.
        "SELECT ^id ** note FROM orders",
    ] {
        assert_eq!(refuse(&shop, sql), GENERAL, "{sql}");
    }
}

/// The engine reads the head of a source again when it binds the SELECT; the
/// place it gives then is in kurama's own CREATE VIEW.
#[test]
fn data_refusal_takes_no_place_from_a_source_that_changed() {
    let connection = Connection::open(&[], Arc::default()).unwrap();
    let file = tempfile::NamedTempFile::with_suffix(".csv").unwrap();
    std::fs::write(&file, "id\n1\n").unwrap();
    let path = sql_string(&file.path().to_string_lossy());
    let view = format!("CREATE VIEW orders AS SELECT * FROM read_csv({path})");
    connection.execute(&view, "source schema").unwrap();
    std::fs::write(&file, b"\xff\xfe\x00zz\n\x80,,,\"\n").unwrap();
    let sql = "SELECT id FROM orders /* as long as the CREATE VIEW, or longer */";
    assert_eq!(refuse(&connection, sql), GENERAL);
    drop(file);
    let gone = select(&connection, "SELECT id FROM orders", &["orders"]);
    assert!(
        matches!(gone, Err(DataError::Engine("source schema"))),
        "{gone:?}"
    );
}
