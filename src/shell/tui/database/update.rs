//! Table explorer state and its pure transitions.
//!
//! One request runs at a time: a key that would start another while one
//! runs says so and does nothing, and `Esc` stops the running one. The table
//! list is fetched a page at a time as the selection reaches its end, and
//! the filter reads only what was fetched. No I/O, no clock: the runtime
//! runs the effects and tells the update how long a request has taken.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use strum::VariantArray;

use super::effects::{DbAsk, DbEffect};
use super::grid_view::GridView;
use super::messages::{Answer, Answered, DbMessage, Failure};
use super::model::{
    CellDetail, DbModal, DbModel, Focus, Grid, KeyReader, Reads, Running, Tab, TableEntry,
};
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::CellValue;
use crate::shell::tui::clicks::{ClickTarget, Pane};
use crate::shell::tui::components::list_navigation::moved_selection;
use crate::shell::tui::components::{LineInput, closes_box, opens_help};

/// What the screen says when a key would start a second request.
pub const BUSY: &str = "a request is running; Esc stops it";

pub fn update(model: &mut DbModel, message: DbMessage) -> Vec<DbEffect> {
    let effects = apply(model, message);
    // See `layout::first_shown`.
    model.first = model.first.min(model.selected);
    if let Some(grid) = model.grid_mut() {
        grid.first = (grid.first.0.min(grid.row), grid.first.1.min(grid.column));
    }
    effects
}

fn apply(model: &mut DbModel, message: DbMessage) -> Vec<DbEffect> {
    match message {
        DbMessage::Key(key) => on_key(model, key),
        DbMessage::Clicked(ClickTarget::Wheel { pane, arrow }) => on_wheel(model, pane, arrow),
        DbMessage::Clicked(target) => {
            on_click(model, target);
            Vec::new()
        }
        DbMessage::Resize => Vec::new(),
        DbMessage::Elapsed(seconds) => {
            if let Some(running) = &mut model.running {
                running.elapsed_secs = seconds;
            }
            Vec::new()
        }
        DbMessage::Answered(answer) => on_answer(model, answer),
        DbMessage::Copied(result) => {
            model.notice = Some(match result {
                Ok(()) => "copied to the clipboard".into(),
                Err(message) => format!("copy failed: {message}"),
            });
            Vec::new()
        }
        DbMessage::SqlEdited(result) => {
            match result {
                Ok(text) => {
                    model.sql = text.trim_end().to_owned().into();
                    model.tab = Tab::Sql;
                    model.focus = Focus::Detail;
                }
                Err(message) => model.modal = Some(DbModal::Error(message)),
            }
            Vec::new()
        }
    }
}

fn on_answer(model: &mut DbModel, answer: Answer) -> Vec<DbEffect> {
    model.running = None;
    let Answer {
        ask,
        outcome,
        elapsed_ms,
    } = answer;
    // What is being typed is not interrupted, unless it is what was asked for.
    let filtering = model.searching || model.finding;
    let is_the_statement = matches!(&ask, DbAsk::Query { sql } if sql == model.sql.as_str());
    let typing = model.types_sql() && !is_the_statement;
    match outcome {
        Err(Failure {
            message,
            stopped,
            sql_fault,
        }) => {
            if stopped {
                // The SQL and the last result stay; the stop is the answer.
                model.last_stop = Some(message);
            } else if let Some(fault) = sql_fault.filter(|_| is_the_statement) {
                if let Some(at) = fault.at {
                    let sql = model.sql.as_str().to_owned();
                    model.sql = LineInput::with_cursor(sql, at.offset);
                }
                model.sql_fault = Some(fault);
                if filtering {
                    model.modal = Some(DbModal::Error(message));
                } else {
                    model.tab = Tab::Sql;
                    model.focus = Focus::Detail;
                }
            } else if typing {
                model.last_stop = message.lines().next().map(str::to_owned);
            } else {
                model.modal = Some(DbModal::Error(message));
            }
            Vec::new()
        }
        Ok(Answered::Listing { result, next }) => {
            model.tables_loaded = true;
            model.more_tables = next;
            model.tables.extend(result.rows.iter().map(|row| {
                let text = |index: usize| {
                    row.get(index)
                        .and_then(CellValue::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                TableEntry {
                    schema: text(0),
                    name: text(1),
                    kind: text(2),
                }
            }));
            model.apply_search();
            // One file has no list to choose from: its rows are what it was
            // opened for. A database is asked nothing a key did not ask.
            if model.summary.reads == Reads::Files && model.tables.len() == 1 {
                return preview(model);
            }
            more_tables(model)
        }
        Ok(Answered::Rows(result, note)) => {
            let tab = match &ask {
                DbAsk::Describe { .. } => Tab::Columns,
                DbAsk::Preview { .. } => Tab::Preview,
                DbAsk::Query { .. } | DbAsk::Tables { .. } => Tab::Result,
            };
            let grid = Some(Grid {
                ask,
                result,
                note,
                elapsed_ms,
                row: 0,
                column: 0,
                first: (0, 0),
                view: GridView::Table,
            });
            match tab {
                Tab::Columns => model.columns = grid,
                Tab::Preview => model.preview = grid,
                Tab::Result | Tab::Sql => model.result = grid,
            }
            if filtering || typing {
                model.notice = Some(format!("{} is ready on its tab", tab.title()));
            } else {
                model.tab = tab;
                model.focus = Focus::Detail;
            }
            Vec::new()
        }
    }
}

/// Ask for a request, unless one is running.
fn ask(model: &mut DbModel, ask: DbAsk) -> Vec<DbEffect> {
    if model.running.is_some() {
        model.notice = Some(BUSY.into());
        return Vec::new();
    }
    model.last_stop = None;
    model.sql_fault = None;
    model.running = Some(Running {
        ask: ask.clone(),
        elapsed_secs: 0,
        stopping: false,
    });
    vec![DbEffect::Ask(ask)]
}

/// The next page of the list, once the selection reaches the last row
/// fetched. A filter reads only what is here, so it fetches nothing.
fn more_tables(model: &mut DbModel) -> Vec<DbEffect> {
    let at_the_end = model.selected + 1 >= model.filtered.len();
    match &model.more_tables {
        Some(after) if at_the_end && model.search.is_empty() && model.running.is_none() => {
            let after = Some(after.clone());
            ask(model, DbAsk::Tables { after })
        }
        _ => Vec::new(),
    }
}

fn on_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    model.notice = None;
    if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
        return quit(model);
    }
    match model.key_reader() {
        KeyReader::Modal => on_modal_key(model, key),
        KeyReader::Filter => on_search_key(model, key),
        KeyReader::Find => on_find_key(model, key),
        KeyReader::Sql | KeyReader::Pane if key.code == KeyCode::Esc && model.running.is_some() => {
            stop(model)
        }
        KeyReader::Sql => on_sql_key(model, key),
        KeyReader::Pane => on_pane_key(model, key),
    }
}

fn on_modal_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    if closes_box(key.code) {
        model.modal = None;
    }
    match &model.modal {
        Some(DbModal::Cell(cell)) if key.code == KeyCode::Char('y') => {
            vec![DbEffect::CopyToClipboard {
                text: cell.value.clone().unwrap_or_default(),
            }]
        }
        _ => Vec::new(),
    }
}

fn stop(model: &mut DbModel) -> Vec<DbEffect> {
    match &mut model.running {
        Some(running) if !running.stopping => {
            running.stopping = true;
            vec![DbEffect::Stop]
        }
        _ => Vec::new(),
    }
}

fn on_pane_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    // Keys every side shares.
    match key.code {
        KeyCode::Char('q') => return quit(model),
        code if opens_help(code) => {
            model.modal = Some(DbModal::Help);
            return Vec::new();
        }
        KeyCode::Char('p') => return preview(model),
        KeyCode::Char('c') => return copy_command(model),
        KeyCode::Char('s') => {
            model.tab = Tab::Sql;
            model.focus = Focus::Detail;
            return Vec::new();
        }
        KeyCode::Char('e') => {
            return vec![DbEffect::EditSql {
                text: model.sql.as_str().to_owned(),
            }];
        }
        KeyCode::F(5) => return run_sql(model),
        _ => {}
    }
    match model.focus {
        Focus::Tables => on_tables_key(model, key),
        Focus::Detail => on_grid_key(model, key),
    }
}

/// Select what was clicked. Unlike a key, a click on the last table fetches
/// no more of them: it asks the database for nothing.
fn on_click(model: &mut DbModel, target: ClickTarget) {
    model.notice = None;
    model.searching = false;
    model.finding = false;
    match target {
        ClickTarget::Tab(index) => {
            model.tab = Tab::VARIANTS[index];
            model.focus = Focus::Detail;
        }
        ClickTarget::Row { row, first } => {
            (model.selected, model.first) = (row, first);
            model.focus = Focus::Tables;
        }
        ClickTarget::Cell { row, column, first } => {
            model.focus = Focus::Detail;
            if let Some(grid) = model.grid_mut() {
                (grid.row, grid.column, grid.first) = (row, column, first);
            }
        }
        ClickTarget::Wheel { .. } => {}
    }
}

/// A filter being typed goes on over the tables, where the arrow keys move
/// too.
fn on_wheel(model: &mut DbModel, pane: Pane, arrow: KeyCode) -> Vec<DbEffect> {
    model.finding = false;
    model.focus = match pane {
        Pane::List => Focus::Tables,
        Pane::Detail => {
            model.searching = false;
            Focus::Detail
        }
    };
    on_key(model, arrow.into())
}

fn on_tables_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    match key.code {
        KeyCode::Enter => describe(model),
        KeyCode::Char('/') => {
            model.searching = true;
            Vec::new()
        }
        KeyCode::Tab | KeyCode::Right => {
            model.focus = Focus::Detail;
            Vec::new()
        }
        code => match moved_selection(code, model.selected, model.filtered.len()) {
            Some(index) => {
                model.selected = index;
                more_tables(model)
            }
            None => Vec::new(),
        },
    }
}

fn on_search_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    match key.code {
        KeyCode::Esc => {
            model.searching = false;
            model.search.clear();
            model.apply_search();
        }
        KeyCode::Enter => model.searching = false,
        KeyCode::Up | KeyCode::Down => {
            if let Some(index) = moved_selection(key.code, model.selected, model.filtered.len()) {
                model.selected = index;
            }
        }
        _ if model.search.handle_key(key) => {
            model.selected = 0;
            model.apply_search();
        }
        _ => {}
    }
    Vec::new()
}

/// Typing moves the selection to the first column whose name has the text;
/// `Enter` keeps it there, `n` goes on to the next one.
fn on_find_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    match key.code {
        KeyCode::Esc => {
            model.finding = false;
            model.find.clear();
        }
        KeyCode::Enter => model.finding = false,
        _ if model.find.handle_key(key) => {
            if let Some(first) = model.found_columns().first() {
                select_column(model, *first);
            }
        }
        _ => {}
    }
    Vec::new()
}

fn select_next_found(model: &mut DbModel) {
    let found = model.found_columns();
    let selected = match model.grid() {
        Some(grid) if model.tab == Tab::Columns => grid.row,
        Some(grid) => grid.column,
        None => return,
    };
    let next = found.iter().find(|index| **index > selected);
    if let Some(index) = next.or(found.first()) {
        select_column(model, *index);
    }
}

/// A column is a row of the Columns tab and a column of the others.
fn select_column(model: &mut DbModel, index: usize) {
    let is_row = model.tab == Tab::Columns;
    if let Some(grid) = model.grid_mut() {
        if is_row {
            grid.row = index;
        } else {
            grid.select_column(index);
        }
    }
}

/// The SQL tab takes letters as text, so its own keys are Enter, F5, ^E
/// and Esc.
fn on_sql_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    match (key.code, key.modifiers) {
        (KeyCode::Enter, _) | (KeyCode::F(5), _) => run_sql(model),
        (KeyCode::Char('e'), KeyModifiers::CONTROL) => vec![DbEffect::EditSql {
            text: model.sql.as_str().to_owned(),
        }],
        (KeyCode::Esc, _) => {
            model.focus = Focus::Tables;
            Vec::new()
        }
        // `?` is typed.
        (KeyCode::F(1), _) => {
            model.modal = Some(DbModal::Help);
            Vec::new()
        }
        (KeyCode::Tab, _) => {
            model.tab = Tab::Result;
            Vec::new()
        }
        (KeyCode::BackTab, _) => {
            model.tab = Tab::Preview;
            Vec::new()
        }
        _ => {
            model.sql.handle_key(key);
            Vec::new()
        }
    }
}

fn on_grid_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    let has_views = matches!(model.tab, Tab::Preview | Tab::Result);
    match key.code {
        KeyCode::Char('v') if has_views => {
            let grid = model.grid_mut();
            if let Some(grid) = grid.filter(|grid| !grid.result.rows.is_empty()) {
                grid.show_next_view();
            }
            return Vec::new();
        }
        KeyCode::Esc => {
            // A chart and a summary close first; the table is under them.
            match model.grid_mut() {
                Some(grid) if !matches!(grid.view, GridView::Table) => {
                    grid.view = GridView::Table;
                }
                _ => model.focus = Focus::Tables,
            }
            return Vec::new();
        }
        KeyCode::Tab => {
            model.tab = model.tab.next();
            return Vec::new();
        }
        KeyCode::BackTab => {
            model.tab = model.tab.previous();
            return Vec::new();
        }
        KeyCode::Char('/') if model.grid().is_some() => {
            model.finding = true;
            model.find.clear();
            return Vec::new();
        }
        KeyCode::Char('n') => {
            select_next_found(model);
            return Vec::new();
        }
        _ => {}
    }
    let Some(grid) = model.grid_mut() else {
        return Vec::new();
    };
    if grid.move_in_view(key.code) {
        return Vec::new();
    }
    let columns = grid.result.columns.len();
    match key.code {
        KeyCode::Left | KeyCode::Char('h') => grid.column = grid.column.saturating_sub(1),
        KeyCode::Right | KeyCode::Char('l') => {
            grid.column = (grid.column + 1).min(columns.saturating_sub(1));
        }
        KeyCode::Enter => {
            if let Some(detail) = cell_detail(grid) {
                model.modal = Some(DbModal::Cell(detail));
            }
        }
        KeyCode::Char('y') => {
            if let Some(value) = grid
                .result
                .rows
                .get(grid.row)
                .and_then(|r| r.get(grid.column))
            {
                return vec![DbEffect::CopyToClipboard {
                    text: value.as_str().unwrap_or_default().to_owned(),
                }];
            }
        }
        KeyCode::Char('Y') => {
            if let Some(row) = grid.result.rows.get(grid.row) {
                return vec![DbEffect::CopyToClipboard {
                    text: row_as_tsv(row),
                }];
            }
        }
        code => {
            if let Some(index) = moved_selection(code, grid.row, grid.result.rows.len()) {
                grid.row = index;
            }
        }
    }
    Vec::new()
}

/// The columns of the selected table, or the list of the tables where its
/// first page never came.
fn describe(model: &mut DbModel) -> Vec<DbEffect> {
    if !model.tables_loaded {
        return ask(model, DbAsk::Tables { after: None });
    }
    let Some(table) = model.selected_table() else {
        return Vec::new();
    };
    let request = DbAsk::Describe {
        schema: table.schema.clone(),
        table: table.name.clone(),
    };
    ask(model, request)
}

fn preview(model: &mut DbModel) -> Vec<DbEffect> {
    let Some(table) = model.selected_table() else {
        return Vec::new();
    };
    let request = DbAsk::Preview {
        schema: table.schema.clone(),
        table: table.name.clone(),
    };
    ask(model, request)
}

/// Copy the command that prints what has the keys: the answer on the tab, or
/// the list.
fn copy_command(model: &mut DbModel) -> Vec<DbEffect> {
    let ask = match (model.focus, model.grid()) {
        (Focus::Detail, Some(grid)) => grid.ask.options(),
        (Focus::Detail, None) => {
            model.notice = Some("nothing on this tab yet to copy the command of".into());
            return Vec::new();
        }
        (Focus::Tables, _) => DbAsk::Tables { after: None }.options(),
    };
    let words = model.summary.command.iter().chain(&ask);
    vec![DbEffect::CopyToClipboard {
        text: words
            .map(|word| shell_quote(word))
            .collect::<Vec<_>>()
            .join(" "),
    }]
}

fn run_sql(model: &mut DbModel) -> Vec<DbEffect> {
    if model.sql.as_str().trim().is_empty() {
        model.notice = Some("type a statement first; s opens the SQL tab".into());
        return Vec::new();
    }
    let sql = model.sql.as_str().to_owned();
    ask(model, DbAsk::Query { sql })
}

fn quit(model: &mut DbModel) -> Vec<DbEffect> {
    model.should_exit = true;
    // The runtime stops a running statement and closes the connection on
    // its way out; the update only says the screen is done.
    Vec::new()
}

fn cell_detail(grid: &Grid) -> Option<CellDetail> {
    let column = grid.result.columns.get(grid.column)?;
    let value = grid.result.rows.get(grid.row)?.get(grid.column)?;
    Some(CellDetail {
        column: column.name.clone(),
        data_type: column.data_type.clone(),
        base64: column.encoding.is_some(),
        value: value.as_str().map(str::to_owned),
    })
}

/// One row as tab-separated text, each cell terminal-safe the way the CLI
/// writes it, so a tab or a newline inside a cell cannot add a column.
fn row_as_tsv(row: &[CellValue]) -> String {
    row.iter()
        .map(|value| safe_text(value.as_str().unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\t")
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
