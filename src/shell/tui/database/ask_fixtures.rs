//! Fixtures for a question to an AI: the box in each of its steps, and what a
//! paste leaves.

use super::effects::DbAsk;
use super::messages::{Answer, Answered, DbMessage, Failure};
use super::model::DbModel;
use super::testing::fixtures;
use super::update::update;
use crate::domain::functions::ask_prompt::AskedColumn;
use crossterm::event::KeyCode;

pub fn press(model: &mut DbModel, code: KeyCode) {
    update(model, DbMessage::Key(code.into()));
}

pub fn column(name: &str, data_type: &str, note: Option<&str>) -> AskedColumn {
    AskedColumn {
        name: name.into(),
        data_type: Some(data_type.into()),
        note: note.map(Into::into),
    }
}

/// The answer to the columns that the open box asks for.
pub fn columns_read(model: &mut DbModel) {
    let ask = model.running.as_ref().expect("a request runs").ask.clone();
    let DbAsk::Columns { tables } = &ask else {
        panic!("it asks for the columns");
    };
    let of_one = vec![
        column("id", "bigint", Some("primary key")),
        column(
            "aws_account_id",
            "bigint",
            Some("references aws_accounts.id"),
        ),
    ];
    // One of them may not be read.
    let columns = tables.iter().enumerate().map(|(index, _)| match index {
        3 => Err("the database rejected the statement (42000): SHOW VIEW command denied".into()),
        _ => Ok(of_one.clone()),
    });
    let outcome = Ok(Answered::Columns(columns.collect()));
    update(
        model,
        DbMessage::Answered(Answer {
            ask,
            outcome,
            elapsed_ms: 8,
        }),
    );
}

/// The box as it opens, while the columns are read.
fn asking() -> DbModel {
    let mut model = fixtures::loaded();
    press(&mut model, KeyCode::Char('a'));
    model.running.as_mut().expect("the columns").elapsed_secs = 2;
    model
}

/// `Enter` came before the columns.
fn ask_waiting() -> DbModel {
    let mut model = asking();
    model.ask.question = "accounts without a project".into();
    press(&mut model, KeyCode::Enter);
    model
}

/// A question that is longer than a line of the box.
pub fn asked() -> DbModel {
    let mut model = asking();
    model.ask.question = "プロジェクトごとに登録されているAWSアカウントの数を多い順に知りたい。\
                          アカウントが1つもないプロジェクトも0件として一覧に入れてほしい"
        .into();
    columns_read(&mut model);
    model
}

pub fn ask_copied() -> DbModel {
    let mut model = asked();
    press(&mut model, KeyCode::Enter);
    update(&mut model, DbMessage::Copied(Ok(())));
    model
}

/// The answer was pasted, and it is not the first statement.
fn sql_pasted() -> DbModel {
    let mut model = ask_copied();
    model.sql = "SELECT 1".into();
    let answer = "Here it is:\n\n```sql\n-- by project\nSELECT project_id, count(*)\n\
                  FROM open_projects\nGROUP BY project_id;\n```\nIt counts them.";
    update(&mut model, DbMessage::Pasted(answer.into()));
    model
}

/// An answer that is longer than the tab.
fn sql_pasted_long() -> DbModel {
    let mut model = ask_copied();
    let columns: Vec<_> = (1..=30)
        .map(|n| format!("  sum(m{n:02}) AS m{n:02}"))
        .collect();
    let sql = format!(
        "-- by project\nSELECT project_id,\n{}\nFROM open_projects",
        columns.join(",\n")
    );
    update(&mut model, DbMessage::Pasted(sql.as_str().into()));
    model
}

/// The server refused the statement.
pub fn statement_refused() -> DbModel {
    let mut model = fixtures::sql();
    press(&mut model, KeyCode::Enter);
    let ask = model.running.as_ref().expect("the statement").ask.clone();
    let outcome = Err(Failure {
        message: "DB_REJECTED: the database rejected the statement (42S22): \
                  Unknown column 'status' in 'field list'\n\
                  hint: check the table and column names with --tables and --describe"
            .into(),
        stopped: false,
        sql_fault: None,
        statement_error: Some("SQLSTATE 42S22: Unknown column 'status' in 'field list'".into()),
    });
    update(
        &mut model,
        DbMessage::Answered(Answer {
            ask,
            outcome,
            elapsed_ms: 8,
        }),
    );
    model
}

/// It goes back with its error.
fn ask_correction() -> DbModel {
    let mut model = statement_refused();
    model.ask.question = "orders by status".into();
    press(&mut model, KeyCode::Char('a'));
    columns_read(&mut model);
    model
}

pub fn all() -> Vec<(&'static str, DbModel)> {
    vec![
        ("asking", asking()),
        ("ask_waiting", ask_waiting()),
        ("asked", asked()),
        ("ask_copied", ask_copied()),
        ("sql_pasted", sql_pasted()),
        ("sql_pasted_long", sql_pasted_long()),
        ("statement_refused", statement_refused()),
        ("ask_correction", ask_correction()),
    ]
}
