//! What an answer of the tables changes: the list, a tab, the box of an error,
//! or what goes with a question to an AI.

use super::ask as ask_ai;
use super::effects::{DbAsk, DbEffect};
use super::grid_view::GridView;
use super::messages::{Answer, Answered, Failure};
use super::model::{DbModal, DbModel, Focus, Grid, Reads, Tab, TableEntry};
use super::update::{more_tables, preview};
use crate::domain::functions::ask_prompt::FailedCode;
use crate::domain::types::CellValue;
use crate::shell::tui::ask_box::AskStep;

pub(super) fn on_answer(model: &mut DbModel, answer: Answer) -> Vec<DbEffect> {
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
            statement_error,
        }) => {
            let is_refused = statement_error.is_some();
            if let (DbAsk::Query { sql }, Some(error)) = (&ask, statement_error) {
                let code = sql.clone();
                model.failed = Some(FailedCode { code, error });
            }
            if stopped {
                // The SQL and the last result stay; the stop is the answer.
                model.last_stop = Some(message);
            } else if let DbAsk::Columns { tables } = &ask {
                // The question goes without them, and says why.
                let reason = message.lines().next().unwrap_or_default().to_owned();
                ask_ai::keep_columns(model, tables, tables.iter().map(|_| Err(reason.clone())));
            } else if model.asks() && model.tables_loaded {
                model.last_stop = message.lines().next().map(str::to_owned);
            } else if let Some(fault) = sql_fault.filter(|_| is_the_statement) {
                if let Some(at) = fault.at {
                    let sql = model.sql.as_str().to_owned();
                    model.sql.set(sql, at.offset);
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
            } else if is_refused {
                model.modal = Some(DbModal::StatementError(message));
            } else {
                model.modal = Some(DbModal::Error(message));
            }
            go_on_asking(model)
        }
        Ok(Answered::Columns(columns)) => {
            if let DbAsk::Columns { tables } = &ask {
                ask_ai::keep_columns(model, tables, columns);
            }
            go_on_asking(model)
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
                    columns: None,
                }
            }));
            model.apply_search();
            // One file has no list to choose from: its rows are what it was
            // opened for. A database is asked nothing a key did not ask.
            if model.summary.reads == Reads::Files && model.tables.len() == 1 {
                return preview(model);
            }
            let effects = go_on_asking(model);
            match effects.is_empty() {
                true => more_tables(model),
                false => effects,
            }
        }
        Ok(Answered::Rows(result, note)) => {
            let tab = match &ask {
                DbAsk::Describe { .. } => Tab::Columns,
                DbAsk::Preview { .. } => Tab::Preview,
                DbAsk::Query { .. } | DbAsk::Tables { .. } | DbAsk::Columns { .. } => Tab::Result,
            };
            let was_asked = model.ask.step == AskStep::Sent && !model.asks();
            if tab == Tab::Result && was_asked {
                // It is answered; the next one is another.
                model.ask.question.clear();
            }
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
            go_on_asking(model)
        }
    }
}

/// With the box of a question open, read the next thing that it needs, or send
/// it where it waited for the last one.
fn go_on_asking(model: &mut DbModel) -> Vec<DbEffect> {
    if !model.asks() {
        return Vec::new();
    }
    let effects = ask_ai::read_next(model);
    match model.ask.step {
        AskStep::Waiting(to) if effects.is_empty() => ask_ai::send(model, to),
        _ => effects,
    }
}
