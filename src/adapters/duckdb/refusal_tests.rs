//! What the pinned engine gives for a statement it refuses, and what kurama
//! says about it. `^` marks the place in each statement.

use super::connection::Connection;
use crate::domain::types::dataset::DataError;
use std::sync::Arc;

const SOURCES: [&str; 3] = ["orders", "customers", "Übersicht"];

fn shop() -> Connection {
    let shop = Connection::open(&[("threads", "1".into())], Arc::default()).unwrap();
    for (name, columns) in SOURCES.into_iter().zip([
        "1 AS id, 20 AS amount, 'open' AS \"Status\", 'SYNTHETIC_CELL' AS note",
        "1 AS id, 'East' AS region",
        "1 AS \"Größe\"",
    ]) {
        let view = format!("CREATE VIEW \"{name}\" AS SELECT {columns}");
        shop.execute(&view, "source schema").unwrap();
    }
    shop
}

fn refuse(connection: &Connection, marked: &str, sources: &[&str]) -> String {
    let sql = marked.replace('^', "");
    let sources: Vec<String> = sources.iter().map(|name| (*name).to_owned()).collect();
    let error = connection.validate_select(&sql, &sources).unwrap_err();
    let DataError::Sql(fault) = &error else {
        panic!("{marked}: {error}");
    };
    assert_eq!(fault.at.map(|at| at.offset), marked.find('^'), "{marked}");
    error.to_string()
}

#[test]
fn data_refusal_names_the_unknown_column_and_the_closest_one() {
    let shop = shop();
    for (sql, expected) in [
        (
            "SELECT ^amout FROM orders",
            "no column \"amout\" in the sources; did you mean \"amount\"? (line 1, column 8)",
        ),
        (
            "-- 注文\nSELECT '日本語', ^o.AMOUT\nFROM orders o",
            "no column \"AMOUT\" in the sources; did you mean \"amount\"? (line 2, column 15)",
        ),
        (
            "WITH t AS (SELECT * FROM orders) SELECT ^t.statu FROM t",
            "no column \"statu\" in the sources; did you mean \"Status\"? (line 1, column 41)",
        ),
        (
            "SELECT id FROM orders o JOIN customers c ON ^c.\"re\"\"gion\" = o.id",
            "no column \"re\"\"gion\" in the sources; did you mean \"region\"? (line 1, column 45)",
        ),
        (
            "SELECT ^grÖße FROM \"Übersicht\"",
            "no column \"grÖße\" in the sources; did you mean \"Größe\"? (line 1, column 8)",
        ),
        (
            "SELECT ^regin FROM orders",
            "no column \"regin\" in the sources (line 1, column 8)",
        ),
        (
            "SELECT ^REGION FROM orders",
            "no column \"REGION\" here; the source \"customers\" has one (line 1, column 8)",
        ),
        (
            "SELECT ^c.amount FROM orders o, customers c",
            "no column \"amount\" here; the source \"orders\" has one (line 1, column 8)",
        ),
    ] {
        assert_eq!(refuse(&shop, sql, &SOURCES), expected, "{sql}");
    }
}

#[test]
fn data_refusal_names_the_unknown_table_and_the_closest_one() {
    let shop = shop();
    for (sql, expected) in [
        (
            "SELECT * FROM orders JOIN ^custmers USING (id)",
            "no table \"custmers\" in the sources; did you mean \"customers\"? (line 1, column 27)",
        ),
        (
            "SELECT * FROM ^main.Ordrs o",
            "no table \"main.Ordrs\" in the sources; did you mean \"orders\"? (line 1, column 15)",
        ),
        // The engine folds the case of ASCII letters only.
        (
            "SELECT * FROM ^\"übersicht\"",
            "no table \"übersicht\" in the sources; did you mean \"Übersicht\"? (line 1, column 15)",
        ),
        (
            "SELECT * FROM ^duckdb_views",
            "no table \"duckdb_views\" in the sources (line 1, column 15)",
        ),
        (
            "SELECT * FROM ^'s3://bucket/key?signature=SYNTHETIC_SECRET'",
            "no such table in the sources (line 1, column 15)",
        ),
    ] {
        assert_eq!(refuse(&shop, sql, &SOURCES), expected, "{sql}");
    }
    assert_eq!(
        refuse(&shop, "SELECT * FROM ^sales", &["orders"]),
        "no table \"sales\" in the sources; did you mean \"orders\"? (line 1, column 15)"
    );
}

#[test]
fn data_refusal_says_where_the_syntax_is_wrong_without_a_literal() {
    let shop = shop();
    for (sql, expected) in [
        (
            "SELECT amount\nFORM ^orders",
            "syntax error near \"orders\" (line 2, column 6)",
        ),
        (
            "SELECT id \"a\" ^\"b c\" FROM orders",
            "syntax error near \"b c\" (line 1, column 15)",
        ),
        (
            "SELECT 'a' ^'SYNTHETIC_SECRET' FROM orders",
            "syntax error in the statement (line 1, column 12)",
        ),
        (
            "SELECT 1 one ^$$SYNTHETIC_SECRET$$",
            "syntax error in the statement (line 1, column 14)",
        ),
        (
            "SELECT ^'SYNTHETIC_SECRET",
            "syntax error in the statement (line 1, column 8)",
        ),
    ] {
        assert_eq!(refuse(&shop, sql, &SOURCES), expected, "{sql}");
    }
}

#[test]
fn data_refusal_tells_a_statement_that_is_no_select() {
    let shop = shop();
    for sql in [
        "DELETE FROM orders",
        "COPY orders TO 'SYNTHETIC_SECRET.csv'",
        "SELECT 1; DROP VIEW orders",
    ] {
        assert_eq!(
            refuse(&shop, sql, &SOURCES),
            "the statement is not a SELECT; only one read-only SELECT runs here"
        );
    }
}

#[test]
fn data_refusal_keeps_the_general_message_for_any_other_reason() {
    let shop = shop();
    let general = "SQL must be one read-only SELECT; check syntax and column names with --describe";
    for (sql, place) in [
        ("SELECT 1; SELECT 2", ""),
        ("SELECT r.stat FROM range(3) r", ""),
        ("", ""),
        (
            "SELECT * FROM ^read_csv('SYNTHETIC_SECRET.csv')",
            " (line 1, column 15)",
        ),
        ("SELECT ^id FROM orders, customers", " (line 1, column 8)"),
        ("SELECT ^ordrs.amount FROM orders", " (line 1, column 8)"),
        (
            "SELECT ^nope('SYNTHETIC_SECRET') FROM orders",
            " (line 1, column 8)",
        ),
    ] {
        assert_eq!(
            refuse(&shop, sql, &SOURCES),
            format!("{general}{place}"),
            "{sql}"
        );
    }
}
