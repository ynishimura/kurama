//! Fixtures for a result shown as a chart or as a summary of its columns.

use serde_json::{Value, json};

use super::model::DbModel;
use super::testing::fixtures;
use crate::domain::types::database::{DbColumn, DbResult};

/// A result of a statement, opened on the view `v` shows after `presses`.
fn shown(columns: Vec<DbColumn>, rows: Vec<Vec<Value>>, cell: (usize, usize)) -> DbModel {
    let mut model = fixtures::result();
    let grid = model.result.as_mut().unwrap();
    grid.result = DbResult::new(columns, fixtures::cells(rows), None, 0);
    (grid.row, grid.column) = cell;
    grid.show_next_view();
    model
}

/// Totals on both sides of zero, a NULL, an infinity, a full-width name and
/// a control character.
fn chart() -> DbModel {
    let row = |name: &str, total: Option<&str>| {
        vec![json!(name), total.map_or(Value::Null, |total| json!(total))]
    };
    shown(
        vec![
            fixtures::text("region", "varchar(64)"),
            fixtures::text("sum(total)", "decimal(30,10)"),
        ],
        vec![
            row("東京リージョン", Some("184200.5000000000")),
            row("us-east-1", Some("97310.2500000000")),
            row("eu-west-1", Some("-42100.0000000000")),
            row(
                "a region whose name is longer than its column",
                Some("12.0000000000"),
            ),
            row("tab\there", Some("-0.0100000000")),
            row("nothing", None),
            row("no end", Some("Infinity")),
        ],
        (2, 0),
    )
}

/// The rows of a table, counted per value; the bound cut them.
fn chart_counts() -> DbModel {
    let mut model = fixtures::preview();
    let grid = model.preview.as_mut().unwrap();
    let statuses = ["open", "paid", "paid", "refunded", "paid", "open"];
    let rows = (0..1000).map(|n: usize| {
        let status = statuses
            .get(n % 7)
            .map_or(Value::Null, |status| json!(status));
        vec![json!(n.to_string()), status]
    });
    grid.result = DbResult::new(
        vec![
            fixtures::text("id", "bigint"),
            fixtures::text("status", "varchar(16)"),
        ],
        fixtures::cells(rows.collect()),
        grid.result.stop_reason(),
        0,
    );
    (grid.row, grid.column) = (0, 1);
    grid.show_next_view();
    model
}

/// Eight weeks of a number, one day without it.
fn chart_line() -> DbModel {
    let rows = (0..56usize).map(|n| {
        let day = format!("2024-{:02}-{:02}", 1 + n / 28, 1 + n % 28);
        let orders = 120 + 3 * n + [0, 8, 14, 11, 5, 0, 60][n % 7] * (1 + n / 14);
        let orders = if n == 20 {
            Value::Null
        } else {
            json!(orders.to_string())
        };
        vec![json!(day), orders]
    });
    shown(
        vec![
            fixtures::text("day", "date"),
            fixtures::text("orders", "bigint"),
        ],
        rows.collect(),
        (41, 1),
    )
}

fn chart_nothing() -> DbModel {
    shown(
        vec![fixtures::text("n", "bigint")],
        vec![vec![json!("4")], vec![json!("2")]],
        (0, 0),
    )
}

/// Every kind of column: numbers of any length, NULL and an empty string,
/// full-width text, a control character, binary cells, JSON.
fn summary() -> DbModel {
    let mut model = fixtures::preview();
    let grid = model.preview.as_mut().unwrap();
    grid.column = 4;
    grid.show_next_view();
    grid.show_next_view();
    model
}

pub fn all() -> Vec<(&'static str, DbModel)> {
    vec![
        ("chart", chart()),
        ("chart_counts", chart_counts()),
        ("chart_line", chart_line()),
        ("chart_nothing", chart_nothing()),
        ("summary", summary()),
    ]
}
