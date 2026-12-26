//! A question to an AI about the open tables: what goes with it, when that is
//! read, and what is done with a paste, which is the answer.

use crossterm::event::KeyEvent;

use super::effects::{DbAsk, DbEffect};
use super::model::{DbModal, DbModel, Focus, KeyReader, ReadColumns, Tab, TableEntry};
use super::update::ask;
use crate::domain::functions::ask_prompt::{
    AskedTable, FailedCode, Prompt, SqlQuestion, sql_prompt,
};
use crate::domain::functions::model_context::{FittedPrompt, fit_prompt};
use crate::domain::functions::pasted_answer::AnswerLanguage;
use crate::domain::types::asked_ai::AskedAi;
use crate::domain::types::limits::ASK;
use crate::shell::tui::ask_box::{
    ANSWERED, AskAction, AskEffect, AskNews, AskStep, AskedWith, NO_QUESTION, PASTED, Paste,
    SendTo, read_paste,
};

/// Open the box, and read what goes with the question while it is typed: once
/// more what could not be read the last time.
pub fn open(model: &mut DbModel) -> Vec<DbEffect> {
    for table in &mut model.tables {
        table.columns.take_if(|columns| columns.is_err());
    }
    model.sql.settle();
    let look = DbEffect::Ai(model.ask.open());
    model.modal = Some(DbModal::Ask);
    let mut effects = read_next(model);
    effects.push(look);
    effects
}

/// The next request that the question needs, while no other one runs: the list
/// of the tables, then their columns.
pub fn read_next(model: &mut DbModel) -> Vec<DbEffect> {
    if model.running.is_some() {
        return Vec::new();
    }
    if !model.tables_loaded {
        return ask(model, DbAsk::Tables { after: None });
    }
    let asked = tables_in_order(model);
    let unread = asked.columns_of.iter().map(|index| &model.tables[*index]);
    let tables: Vec<_> = unread
        .filter(|table| table.columns.is_none())
        .map(|table| (table.schema.clone(), table.name.clone()))
        .collect();
    match tables.is_empty() {
        true => Vec::new(),
        false => ask(model, DbAsk::Columns { tables }),
    }
}

/// Keep the columns that were read, in the order they were asked for.
pub fn keep_columns(
    model: &mut DbModel,
    asked: &[(String, String)],
    columns: impl IntoIterator<Item = ReadColumns>,
) {
    for ((schema, name), columns) in asked.iter().zip(columns) {
        let is_it = |table: &&mut TableEntry| table.schema == *schema && table.name == *name;
        if let Some(table) = model.tables.iter_mut().find(is_it) {
            table.columns = Some(columns);
        }
    }
}

pub fn on_key(model: &mut DbModel, key: KeyEvent) -> Vec<DbEffect> {
    match model.ask.handle_key(key) {
        AskAction::Stay => Vec::new(),
        AskAction::Close => {
            model.modal = None;
            Vec::new()
        }
        AskAction::Stop => vec![DbEffect::Ai(AskEffect::Stop)],
        AskAction::Send(_) if model.ask.is_empty() && failed(model).is_none() => {
            model.notice = Some(NO_QUESTION.into());
            Vec::new()
        }
        AskAction::Send(to) if model.running.is_some() => {
            model.ask.step = AskStep::Waiting(to);
            Vec::new()
        }
        AskAction::Send(to) => send(model, to),
    }
}

pub fn send(model: &mut DbModel, to: SendTo) -> Vec<DbEffect> {
    match to {
        SendTo::Clipboard => {
            let text = prompt(model, ASK.schema_chars).text;
            vec![DbEffect::CopyToClipboard { text }]
        }
        SendTo::Ai => {
            let prompt = fitted(model).prompt.text;
            let send = model.ask.send(prompt);
            send.map(DbEffect::Ai).into_iter().collect()
        }
    }
}

/// The answer of an AI goes where a pasted one does.
pub fn on_news(model: &mut DbModel, news: AskNews) -> Vec<DbEffect> {
    if let Some(sql) = model.ask.take_news(news, AnswerLanguage::Sql) {
        take_statement(model, sql);
        model.notice = Some(ANSWERED.into());
    }
    Vec::new()
}

/// The statement of the SQL tab, where it is the one that failed.
fn failed(model: &DbModel) -> Option<&FailedCode> {
    let failed = model.failed.as_ref();
    failed.filter(|failed| failed.code == model.sql.as_str())
}

/// The tables as the question has them.
struct TablesInOrder {
    /// Whose columns go with it: the selected one, then those the filter shows.
    columns_of: Vec<usize>,
    /// The others, by name.
    names_of: Vec<usize>,
}

/// All of them have their columns while they are few.
fn tables_in_order(model: &DbModel) -> TablesInOrder {
    let selected = model.filtered.get(model.selected);
    let shown = selected.into_iter().chain(&model.filtered).copied();
    let mut is_taken = vec![false; model.tables.len()];
    let mut order: Vec<usize> = shown
        .chain(0..model.tables.len())
        .filter(|index| !std::mem::replace(&mut is_taken[*index], true))
        .collect();
    let described = match model.tables.len() <= ASK.tables {
        true => model.tables.len(),
        false => model.filtered.len().min(ASK.tables),
    };
    let names_of = order.split_off(described);
    TablesInOrder {
        columns_of: order,
        names_of,
    }
}

/// As much as the AI that Enter asks has room for.
fn fitted(model: &DbModel) -> FittedPrompt {
    let context = model.ask.named().and_then(AskedAi::context);
    fit_prompt(context, |schema_chars| prompt(model, schema_chars))
}

fn prompt(model: &DbModel, schema_chars: usize) -> Prompt {
    let TablesInOrder {
        columns_of,
        names_of,
    } = tables_in_order(model);
    let dialect = &model.summary.dialect;
    let table = |index: usize, has_columns: bool| {
        let table = &model.tables[index];
        let columns = match &table.columns {
            Some(Ok(columns)) if has_columns => columns.as_slice(),
            _ => &[],
        };
        AskedTable {
            name: dialect.table_name(&table.schema, &table.name),
            columns,
        }
    };
    let described = columns_of.into_iter().map(|index| table(index, true));
    let named = names_of.into_iter().map(|index| table(index, false));
    sql_prompt(&SqlQuestion {
        question: model.ask.question.as_str(),
        failed: failed(model),
        dialect,
        max_rows: model.summary.max_rows,
        tables: described.chain(named).collect(),
        more_tables: model.more_tables.is_some(),
        schema_chars,
    })
}

/// What the box says of it.
pub fn asked_with(model: &DbModel) -> AskedWith {
    let reading = |running: &super::model::Running| {
        format!("{}… {} s", running.ask.label(), running.elapsed_secs)
    };
    let not_listed = model.more_tables.is_some();
    let not_listed =
        not_listed.then(|| "Tables the list has not fetched are not in it.".to_owned());
    let fitted = fitted(model);
    AskedWith {
        contents: match &model.running {
            Some(running) => Err(reading(running)),
            None => Ok(fitted.prompt.contents),
        },
        is_cut: fitted.is_cut,
        notes: not_read(model).into_iter().chain(not_listed).collect(),
        code: "statement",
        has_failed: failed(model).is_some(),
    }
}

/// The tables that are only named as they cannot be read, and why.
fn not_read(model: &DbModel) -> Option<String> {
    let tables = model.tables.iter();
    let failed: Vec<_> = tables
        .filter_map(|table| match &table.columns {
            Some(Err(reason)) => Some((&table.name, reason)),
            _ => None,
        })
        .collect();
    let (name, reason) = failed.first()?;
    let of = match failed.len() {
        1 => (*name).clone(),
        count => format!("{count} tables. {name}"),
    };
    Some(format!("Without the columns of {of}: {reason}"))
}

/// A paste is the answer: its statement takes the place of the one there, for
/// the person to look at from its first line.
pub fn on_paste(model: &mut DbModel, pasted: &str) -> Vec<DbEffect> {
    let typed = (model.key_reader() == KeyReader::Sql).then_some(&model.sql);
    model.notice = None;
    let sql = match read_paste(pasted, AnswerLanguage::Sql, typed) {
        Paste::Answer(sql) => sql,
        Paste::Text(text) => {
            model.sql.insert_paste(&text);
            return Vec::new();
        }
        Paste::Refused(why) => {
            model.notice = Some(why.into());
            return Vec::new();
        }
    };
    take_statement(model, sql);
    model.notice = Some(PASTED.into());
    let stop = model.ask.stop_asking();
    stop.map(DbEffect::Ai).into_iter().collect()
}

fn take_statement(model: &mut DbModel, sql: String) {
    model.sql.replace(sql, 0);
    model.sql_fault = None;
    model.modal = None;
    model.searching = false;
    model.finding = false;
    model.tab = Tab::Sql;
    model.focus = Focus::Detail;
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
