//! Fixtures for every database explorer state and the explorer's UI
//! contract, for the render regression (`view_snapshot_tests.rs`) and the
//! update tests.

use ratatui::buffer::Buffer;
use serde_json::{Value, json};

use super::ask_fixtures;
use super::chart_fixtures;
use super::effects::DbAsk;
use super::grid_view::GridView;
use super::messages::{Answer, DbMessage, Failure};
use super::model::{
    CellDetail, DbModal, DbModel, DbSummary, Focus, Grid, Reads, Running, Tab, TableEntry,
};
use super::update::update;
use super::view::{READ_ONLY_BADGE, app_title, hints, render};
use crate::domain::functions::ask_prompt::{Dialect, SqlEngine};
use crate::domain::types::CellValue;
use crate::domain::types::database::{DbColumn, DbEncoding, DbResult, DbStopReason};
use crate::domain::types::dataset::{SqlFault, SqlFaultKind, SqlPosition};
use crate::domain::types::{NameList, PlainName};
use crate::shell::tui::ask_box::BOX_TITLE;
use crate::shell::tui::components::LineInput;
use crate::shell::tui::testing::{
    buffer_lines, cell, column_of, has_style, modal_violations, render_frame,
};
use crate::shell::tui::theme::{self, Tone};

pub fn render_buffer(model: &DbModel, width: u16, height: u16) -> Buffer {
    render_frame(width, height, |frame| render(frame, model))
}

/// Violations of the database explorer's contract: the title and the
/// read-only badge in the header, the primary hint in the footer, a panel
/// ending above the footer, the selected table marked in the selection
/// style, a modal inside the viewport in its tone.
pub fn check_contract(model: &DbModel, buffer: &Buffer) -> Vec<String> {
    let lines = buffer_lines(buffer);
    let height = lines.len();
    let mut violations = Vec::new();
    if !lines[0].contains(app_title(model.summary.reads)) {
        violations.push(format!(
            "header row does not show the title: {:?}",
            lines[0]
        ));
    }
    match column_of(&lines[0], READ_ONLY_BADGE) {
        Some(x) => {
            if !has_style(cell(buffer, x, 0), theme::badge_on()) {
                violations.push("the READ ONLY badge is not drawn in its on style".into());
            }
        }
        None => violations.push(format!("header lacks the READ ONLY badge: {:?}", lines[0])),
    }
    let footer = &lines[height - 1];
    if let Some((key, action)) = hints(model).first()
        && !footer.contains(&format!("{key} {action}"))
    {
        violations.push(format!(
            "footer lacks the primary hint {key} {action}: {footer:?}"
        ));
    }
    if height >= 4 && !lines[height - 2].contains(theme::BORDER.bottom_left) {
        violations.push(format!(
            "row above the footer is not a panel bottom border: {:?}",
            lines[height - 2]
        ));
    }
    let modal = match &model.modal {
        Some(DbModal::Help) => Some(("Help", Tone::Info)),
        Some(DbModal::Cell(_)) => Some(("Cell", Tone::Info)),
        Some(DbModal::Error(_) | DbModal::StatementError(_)) => Some(("Error", Tone::Danger)),
        Some(DbModal::Ask) => Some((BOX_TITLE, Tone::Info)),
        None => None,
    };
    if let Some((title, tone)) = modal {
        violations.extend(modal_violations(buffer, &lines, title, tone));
    } else if model.focus == Focus::Tables
        && let Some(table) = model.selected_table()
    {
        let marked = format!("{}{}", theme::SELECTION_MARKER, table.name);
        match lines
            .iter()
            .enumerate()
            .find_map(|(y, line)| column_of(line, &marked).map(|x| (y, x)))
        {
            None => violations.push(format!("the selected table {} is not marked", table.name)),
            Some((y, x)) => {
                if !has_style(cell(buffer, x, y), theme::selection()) {
                    violations.push("the selection marker is not in the selection style".into());
                }
            }
        }
    }
    violations
}

pub mod fixtures {
    use super::*;

    pub fn text(name: &str, data_type: &str) -> DbColumn {
        DbColumn {
            name: name.into(),
            data_type: Some(data_type.into()),
            encoding: None,
            storage: None,
        }
    }

    pub fn table(schema: &str, name: &str, kind: &str) -> TableEntry {
        TableEntry {
            schema: schema.into(),
            name: name.into(),
            kind: kind.into(),
            columns: None,
        }
    }

    /// A page of the table list as the catalog answers it.
    pub fn listing(names: &[&str]) -> DbResult {
        DbResult::new(
            vec![
                text("schema", "text"),
                text("name", "text"),
                text("type", "text"),
            ],
            names
                .iter()
                .map(|name| vec!["main".into(), (*name).into(), "table".into()])
                .collect(),
            None,
            0,
        )
    }

    /// Cells from their JSON: the short form `json!` has for a row.
    pub fn cells(rows: Vec<Vec<Value>>) -> Vec<Vec<CellValue>> {
        let row = |row: Vec<Value>| row.into_iter().map(CellValue::from).collect();
        rows.into_iter().map(row).collect()
    }

    pub fn rows(columns: &[&str], rows: Vec<Vec<Value>>) -> DbResult {
        DbResult::new(
            columns.iter().map(|name| text(name, "TEXT")).collect(),
            cells(rows),
            None,
            0,
        )
    }

    pub fn loading() -> DbModel {
        DbModel::new(DbSummary {
            reads: Reads::Database,
            name: "app".into(),
            engine: "sqlite 3.46.0".into(),
            database: "/srv/app.sqlite3".into(),
            access: None,
            command: vec!["kurama".into(), "db".into(), "app".into()],
            dialect: Dialect::new(SqlEngine::Sqlite, Some("3.46.0"), Some("main")),
            max_rows: 1000,
        })
    }

    /// `Esc` stopped the first listing.
    pub fn unlisted() -> DbModel {
        let mut model = loading();
        let stopped = Answer {
            ask: DbAsk::Tables { after: None },
            outcome: Err(Failure {
                message:
                    "DB_FAILED: the statement was interrupted and the database confirmed it stopped"
                        .into(),
                stopped: true,
                sql_fault: None,
                statement_error: None,
            }),
            elapsed_ms: 900,
        };
        update(&mut model, DbMessage::Answered(stopped));
        model
    }

    pub fn loaded() -> DbModel {
        let mut model = loading();
        model.running = None;
        model.summary = DbSummary {
            reads: Reads::Database,
            name: "cmp-dev".into(),
            engine: "mysql 8.4.3".into(),
            database: "portnoy".into(),
            access: Some("via ssm i-0abc1234def567890".into()),
            command: vec!["kurama".into(), "db".into(), "cmp-dev".into()],
            dialect: Dialect::new(SqlEngine::Mysql, Some("8.4.3"), Some("portnoy")),
            max_rows: 1000,
        };
        model.tables = vec![
            table("portnoy", "aws_accounts", "table"),
            table("portnoy", "aws_account_addresses", "table"),
            table("portnoy", "projects", "table"),
            table("portnoy", "open_projects", "view"),
        ];
        model.more_tables = Some(("portnoy".into(), "open_projects".into()));
        model.tables_loaded = true;
        model.apply_search();
        model
    }

    pub fn columns() -> DbModel {
        let mut model = loaded();
        let row = |cells: [Option<&str>; 6]| {
            cells
                .into_iter()
                .map(|cell| cell.map_or(Value::Null, |text| json!(text)))
                .collect()
        };
        model.columns = Some(Grid {
            ask: DbAsk::Describe {
                schema: "portnoy".into(),
                table: "aws_accounts".into(),
            },
            result: rows(
                &[
                    "column",
                    "declared_type",
                    "nullable",
                    "has_default",
                    "primary_key",
                    "references",
                ],
                vec![
                    row([
                        Some("account_id"),
                        Some("varchar(12)"),
                        Some("false"),
                        Some("false"),
                        Some("true"),
                        None,
                    ]),
                    row([
                        Some("project_id"),
                        Some("bigint"),
                        Some("false"),
                        Some("false"),
                        Some("false"),
                        Some("projects.id"),
                    ]),
                    row([
                        Some("enabled"),
                        Some("tinyint(1)"),
                        Some("false"),
                        Some("true"),
                        Some("false"),
                        None,
                    ]),
                ],
            ),
            note: None,
            elapsed_ms: 4,
            row: 0,
            column: 0,
            first: (0, 0),
            view: GridView::Table,
        });
        model.tab = Tab::Columns;
        model
    }

    /// Same-named columns, NULL and an empty string, a long cell, full-width
    /// text, a control character, a DECIMAL and a big integer, a base64
    /// column and JSON, cut at max_rows.
    pub fn preview() -> DbModel {
        let mut model = columns();
        let mut binary = text("payload", "blob");
        binary.encoding = Some(DbEncoding::Base64);
        model.preview = Some(Grid {
            ask: DbAsk::Preview {
                schema: "portnoy".into(),
                table: "aws_accounts".into(),
            },
            result: DbResult::new(
                vec![
                    text("id", "bigint"),
                    text("id", "bigint"),
                    text("note", "text"),
                    text("name", "varchar(64)"),
                    text("amount", "decimal(30,10)"),
                    binary,
                    text("settings", "json"),
                ],
                cells(vec![
                    vec![
                        json!("1"),
                        json!("10"),
                        Value::Null,
                        json!("ACME"),
                        json!("12345678901234567890.1234567890"),
                        json!("AAEC/w=="),
                        json!("{\"region\":\"ap-northeast-1\"}"),
                    ],
                    vec![
                        json!("9223372036854775807"),
                        json!("11"),
                        json!(""),
                        json!("日本語の名前"),
                        json!("0.0000000001"),
                        Value::Null,
                        json!("{}"),
                    ],
                    vec![
                        json!("3"),
                        json!("12"),
                        json!(
                            "a very long note that goes on and on well past any column width the table would give it"
                        ),
                        json!("tab\there"),
                        Value::Null,
                        json!(""),
                        json!("[]"),
                    ],
                ]),
                Some(DbStopReason::MaxRows),
                0,
            ),
            note: None,
            elapsed_ms: 12,
            row: 1,
            column: 3,
            first: (0, 0),
            view: GridView::Table,
        });
        model.tab = Tab::Preview;
        model.focus = Focus::Detail;
        model
    }

    pub fn sql() -> DbModel {
        let mut model = preview();
        model.tab = Tab::Sql;
        model.sql = "SELECT status, count(*) FROM orders GROUP BY status".into();
        model
    }

    pub fn running() -> DbModel {
        let mut model = sql();
        model.running = Some(Running {
            ask: DbAsk::Query {
                sql: model.sql.as_str().to_owned(),
            },
            elapsed_secs: 3,
            stopping: false,
        });
        model
    }

    pub fn result() -> DbModel {
        let mut model = sql();
        model.result = Some(Grid {
            ask: DbAsk::Query {
                sql: model.sql.as_str().to_owned(),
            },
            result: rows(
                &["status", "count(*)"],
                vec![
                    vec![json!("open"), json!("2")],
                    vec![json!("paid"), json!("1")],
                ],
            ),
            note: None,
            elapsed_ms: 2,
            row: 0,
            column: 1,
            first: (0, 0),
            view: GridView::Table,
        });
        model.tab = Tab::Result;
        model
    }

    pub fn stopped() -> DbModel {
        let mut model = result();
        model.last_stop = Some(
            "DB_FAILED: the statement was interrupted and the database confirmed it stopped".into(),
        );
        model
    }

    pub fn no_rows() -> DbModel {
        let mut model = result();
        if let Some(grid) = &mut model.result {
            grid.result = rows(&["status", "count(*)"], Vec::new());
        }
        model
    }

    pub fn cell_detail() -> DbModel {
        let mut model = preview();
        model.modal = Some(DbModal::Cell(CellDetail {
            column: "note".into(),
            data_type: Some("text".into()),
            base64: false,
            value: Some(
                "a very long note that goes on and on well past any column width the table would give it"
                    .into(),
            ),
        }));
        model
    }

    /// A value longer than the box at every size.
    pub fn long_cell() -> DbModel {
        let mut model = cell_detail();
        if let Some(DbModal::Cell(cell)) = &mut model.modal {
            let words: Vec<String> = (1..=600).map(|n| format!("word{n}")).collect();
            cell.value = Some(words.join(" "));
        }
        model
    }

    pub fn binary_cell() -> DbModel {
        let mut model = preview();
        model.modal = Some(DbModal::Cell(CellDetail {
            column: "payload".into(),
            data_type: Some("blob".into()),
            base64: true,
            value: Some("AAEC/w==".into()),
        }));
        model
    }

    pub fn error() -> DbModel {
        let mut model = sql();
        model.modal = Some(DbModal::Error(
            "DB_REJECTED: the database refused the statement: no such table: order\n\
             hint: check the table and column names with --tables and --describe"
                .into(),
        ));
        model
    }

    pub fn help() -> DbModel {
        let mut model = loaded();
        model.modal = Some(DbModal::Help);
        model
    }

    pub fn searching() -> DbModel {
        let mut model = loaded();
        model.searching = true;
        model.search = "acc".into();
        model.apply_search();
        model
    }

    pub fn no_match() -> DbModel {
        let mut model = loaded();
        model.search = "zzz".into();
        model.apply_search();
        model
    }

    /// A column looked for in a result wider than the terminal.
    pub fn finding() -> DbModel {
        let mut model = preview();
        model.finding = true;
        model.find = "am".into();
        if let Some(grid) = &mut model.preview {
            grid.column = 3;
        }
        model
    }

    /// A workspace of files, opened with `kurama data`.
    pub fn files() -> DbModel {
        let mut model = DbModel::new(DbSummary {
            reads: Reads::Files,
            name: "lake".into(),
            engine: "duckdb v2.0.1".into(),
            database: "2 sources".into(),
            access: Some("as dev".into()),
            command: vec!["kurama".into(), "data".into(), "lake".into()],
            dialect: Dialect::new(SqlEngine::DuckDb, Some("v2.0.1"), None),
            max_rows: 1000,
        });
        model.running = None;
        model.tables = vec![table("", "orders", "parquet"), table("", "events", "jsonl")];
        model.tables_loaded = true;
        model.apply_search();
        model
    }

    /// The SQL tab of files before anything is typed.
    pub fn files_sql() -> DbModel {
        let mut model = files();
        model.tab = Tab::Sql;
        model.focus = Focus::Detail;
        model
    }

    /// A statement over files that names a column they do not have.
    pub fn files_sql_failed() -> DbModel {
        let mut model = files_sql();
        let sql = "SELECT customer_id,\n  '日本語' AS label, amout\nFROM orders";
        let offset = sql.find("amout").unwrap();
        model.sql = LineInput::with_cursor(sql.into(), offset);
        model.sql_fault = Some(SqlFault {
            kind: SqlFaultKind::UnknownColumn {
                name: PlainName::of(&["amout"]),
                closest: PlainName::of(&["amount"]),
            },
            at: SqlPosition::of(sql, offset),
            known: NameList::of([PlainName::of(&["customer_id"]), PlainName::of(&["amount"])]),
        });
        model
    }

    pub fn all() -> Vec<(&'static str, DbModel)> {
        vec![
            ("loading", loading()),
            ("unlisted", unlisted()),
            ("loaded", loaded()),
            ("columns", columns()),
            ("preview", preview()),
            ("sql", sql()),
            ("running", running()),
            ("result", result()),
            ("stopped", stopped()),
            ("no_rows", no_rows()),
            ("cell", cell_detail()),
            ("long_cell", long_cell()),
            ("binary_cell", binary_cell()),
            ("error", error()),
            ("help", help()),
            ("searching", searching()),
            ("no_match", no_match()),
            ("finding", finding()),
            ("files", files()),
            ("files_sql", files_sql()),
            ("files_sql_failed", files_sql_failed()),
        ]
        .into_iter()
        .chain(chart_fixtures::all())
        .chain(ask_fixtures::all())
        .collect()
    }
}
