//! Database explorer messages: keys, the clock of a running request and the
//! results of effects. Nothing here derives `Debug`: SQL and rows are never
//! logged.

use crossterm::event::KeyEvent;

use super::effects::DbAsk;
use super::model::ReadColumns;
use crate::domain::types::Secret;
use crate::domain::types::database::DbResult;
use crate::domain::types::dataset::SqlFault;
use crate::shell::tui::ask_box::AskNews;
use crate::shell::tui::clicks::ClickTarget;

pub enum DbMessage {
    Key(KeyEvent),
    Clicked(ClickTarget),
    Resize,
    /// Whole seconds the running request has taken; sent once a second
    /// while one runs.
    Elapsed(u64),
    /// The answer to the running request.
    Answered(Answer),
    Copied(Result<(), String>),
    /// A paste, where no input takes its characters.
    Pasted(Secret),
    /// The SQL after `$EDITOR`.
    SqlEdited(Result<String, String>),
    /// What came of a [`DbEffect::Ai`](super::effects::DbEffect::Ai).
    Ai(AskNews),
}

pub struct Answer {
    pub ask: DbAsk,
    pub outcome: Result<Answered, Failure>,
    pub elapsed_ms: u64,
}

pub enum Answered {
    /// A page of the table list and the key the next page starts after.
    Listing {
        result: DbResult,
        next: Option<(String, String)>,
    },
    /// And what is missing from them, when something is.
    Rows(DbResult, Option<String>),
    /// Of each table of a `DbAsk::Columns`.
    Columns(Vec<ReadColumns>),
}

/// Why a request failed, as the screen shows it.
pub struct Failure {
    /// The code, the message and the hint.
    pub message: String,
    /// The person asked for the stop (`Esc`): the failure is what they
    /// wanted, so it is a line under the result and not an error box.
    pub stopped: bool,
    /// What is wrong with the statement and where, when files were read.
    pub sql_fault: Option<SqlFault>,
    /// What is wrong with the statement, for an AI to correct it: without a
    /// value that the database repeats. `None` where something else failed.
    pub statement_error: Option<String>,
}
