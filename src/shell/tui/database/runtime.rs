//! The table explorer's event loop, and the task that reads the tables:
//! `serve` in front of a [`Tables`], which is a database connection here and
//! the file engine in `tui::data`.
//!
//! Unlike the API explorer, a request does not hold the screen: the task
//! runs it while keys keep arriving, so `Esc` can stop it. The screen sends
//! one request at a time over a channel and reads the answer on the next
//! event (a key, or the tick that also redraws the elapsed seconds).
//!
//! [`Connected`] keeps one connection for the whole session and, before every
//! request, forgets an earlier stop; after it, the session ends the request
//! (a server's read guard is rolled back, and the next read opens it again).
//! A connection that was lost, or whose statement nobody could stop, is
//! dropped and opened again on the next request, once; the statement is
//! never run again on its own.

use std::time::Instant;

use tokio::sync::{mpsc, oneshot};

use super::effects::{DbAsk, DbEffect};
use super::messages::{Answer, Answered, DbMessage, Failure};
use super::model::{DbModel, KeyReader};
use super::update::update;
use crate::adapters::aws::ssm_tunnel::OpenTunnel;
use crate::adapters::clipboard::copy_to_clipboard;
use crate::adapters::config::tui::TuiConfig;
use crate::adapters::database::{DbSession, DbTarget, Page};
use crate::adapters::editor::edit_text;
use crate::adapters::error::CoreError;
use crate::domain::functions::ask_prompt::{AskedColumn, describe_rejection};
use crate::domain::types::CellValue;
use crate::domain::types::database::{DbError, DbFailure, DbLimits, DbResult};
use crate::domain::types::dataset::DataError;
use crate::domain::types::limits;
use crate::shell::db_connection::{Waited, wait_for_statement};
use crate::shell::tui::ask_runtime::AskRuntime;
use crate::shell::tui::event::{Event, EventHandler};
use crate::shell::tui::failure::describe;
use crate::shell::tui::session::{StopSignal, TuiApplication};
use crate::shell::tui::terminal::Terminal;

pub struct DbRuntime {
    model: DbModel,
    asks: mpsc::UnboundedSender<(DbAsk, StopSignal)>,
    /// Dropping it stops the request that was sent last.
    running: Option<oneshot::Sender<()>>,
    answers: mpsc::UnboundedReceiver<Answer>,
    /// When the running request was sent; the update gets whole seconds.
    started: Option<Instant>,
    ai: AskRuntime,
}

/// The ends of the channels the task that reads the tables holds.
pub struct WorkerChannels {
    pub asks: mpsc::UnboundedReceiver<(DbAsk, StopSignal)>,
    pub answers: mpsc::UnboundedSender<Answer>,
}

impl DbRuntime {
    pub fn new(model: DbModel, config: &TuiConfig) -> (Self, WorkerChannels) {
        let (asks, ask_rx) = mpsc::unbounded_channel();
        let (answer_tx, answers) = mpsc::unbounded_channel();
        (
            Self {
                model,
                asks,
                running: None,
                answers,
                started: None,
                ai: AskRuntime::new(config),
            },
            WorkerChannels {
                asks: ask_rx,
                answers: answer_tx,
            },
        )
    }

    /// Apply a message, run its effects (and the messages they produce),
    /// then draw.
    async fn handle(
        &mut self,
        message: DbMessage,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        let mut pending = vec![message];
        while let Some(message) = pending.pop() {
            let effects = update(&mut self.model, message);
            for effect in effects {
                if let Some(next) = self.execute(effect, terminal, events)? {
                    pending.push(next);
                }
            }
        }
        terminal.draw(|frame| super::view::render(frame, &self.model))
    }

    fn execute(
        &mut self,
        effect: DbEffect,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<Option<DbMessage>, CoreError> {
        Ok(match effect {
            DbEffect::Ask(ask) => {
                self.started = Some(Instant::now());
                // The task ends only after the screen does, so the send
                // cannot fail while the screen runs.
                let (running, stop) = oneshot::channel();
                self.running = Some(running);
                let _ = self.asks.send((ask, stop));
                None
            }
            DbEffect::Stop => {
                self.running = None;
                None
            }
            DbEffect::CopyToClipboard { text } => Some(DbMessage::Copied(
                copy_to_clipboard(&text).map_err(|error| error.to_string()),
            )),
            DbEffect::EditSql { text } => {
                // The editor owns the terminal and stdin meanwhile.
                terminal.suspend()?;
                let edited = edit_text(&text, "sql");
                let resumed = terminal.resume();
                resumed?;
                Some(DbMessage::SqlEdited(
                    edited.map_err(|error| error.to_string()),
                ))
            }
            DbEffect::Ai(effect) => {
                self.ai.execute(effect, events.waker());
                None
            }
        })
    }

    /// The answers that arrived since the last event, and the elapsed
    /// seconds of the one still running.
    fn arrived(&mut self) -> Vec<DbMessage> {
        let mut messages = Vec::new();
        while let Ok(answer) = self.answers.try_recv() {
            self.started = None;
            messages.push(DbMessage::Answered(answer));
        }
        if let (Some(started), Some(running)) = (self.started, &self.model.running) {
            let seconds = started.elapsed().as_secs();
            if seconds != running.elapsed_secs {
                messages.push(DbMessage::Elapsed(seconds));
            }
        }
        messages
    }
}

#[async_trait::async_trait]
impl TuiApplication for DbRuntime {
    fn should_exit(&self) -> bool {
        self.model.should_exit
    }

    fn types_pastes(&self) -> bool {
        // The statement takes the whole of an answer.
        let reader = self.model.key_reader();
        reader.takes_text() && reader != KeyReader::Sql
    }

    fn draw(&self, terminal: &mut Terminal) -> Result<(), CoreError> {
        terminal.draw(|frame| super::view::render(frame, &self.model))
    }

    async fn initialize(
        &mut self,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        if let Some(first) = &self.model.running {
            let ask = first.ask.clone();
            self.execute(DbEffect::Ask(ask), terminal, events)?;
        }
        Ok(())
    }

    async fn handle_event(
        &mut self,
        event: Event,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        // Each arrived message is handled and drawn; an idle tick draws
        // nothing.
        for message in self.arrived() {
            self.handle(message, terminal, events).await?;
        }
        for news in self.ai.news(&event) {
            self.handle(DbMessage::Ai(news), terminal, events).await?;
        }
        match event {
            Event::Key(key) => self.handle(DbMessage::Key(key), terminal, events).await,
            Event::Mouse(mouse) => match terminal.target_of(mouse) {
                Some(target) => {
                    self.handle(DbMessage::Clicked(target), terminal, events)
                        .await
                }
                None => Ok(()),
            },
            Event::Resize => self.handle(DbMessage::Resize, terminal, events).await,
            Event::Paste(text) => self.handle(DbMessage::Pasted(text), terminal, events).await,
            Event::Tick | Event::Answered => Ok(()),
        }
    }
}

/// What the screen's requests are read from.
#[async_trait::async_trait]
pub trait Tables: Send {
    /// Run one request under the bounds of the CLI, until `stop`.
    async fn answer(&mut self, ask: &DbAsk, stop: StopSignal) -> anyhow::Result<Answered>;

    /// Whether `answer` failed because it was stopped.
    fn was_stopped(&self, error: &anyhow::Error) -> bool;

    async fn close(self);
}

/// Answer requests, one at a time, until the screen closes.
pub async fn serve(mut tables: impl Tables, mut channels: WorkerChannels) {
    while let Some((ask, stop)) = channels.asks.recv().await {
        let started = Instant::now();
        let outcome = tables.answer(&ask, stop).await;
        let outcome = outcome.map_err(|error| Failure {
            stopped: tables.was_stopped(&error),
            message: describe(&error),
            sql_fault: error.downcast_ref().and_then(DataError::sql_fault).cloned(),
            statement_error: match &ask {
                DbAsk::Query { sql } => statement_error(&error, sql),
                _ => None,
            },
        });
        let answer = Answer {
            ask,
            outcome,
            elapsed_ms: started.elapsed().as_millis() as u64,
        };
        if channels.answers.send(answer).is_err() {
            break;
        }
    }
    tables.close().await;
}

/// A database: one connection, each request under its deadline.
pub struct Connected {
    pub target: DbTarget,
    pub session: Option<DbSession>,
    /// What the session goes through.
    pub tunnel: Option<OpenTunnel>,
    pub limits: DbLimits,
}

#[async_trait::async_trait]
impl Tables for Connected {
    async fn answer(&mut self, ask: &DbAsk, stop: StopSignal) -> anyhow::Result<Answered> {
        if self.session.is_none() {
            self.session = Some(DbSession::open(self.target.clone(), &self.limits, false).await?);
        }
        let session = self.session.as_mut().expect("opened above");
        session.cancellation().rearm();
        // The screen stops a request once.
        let mut stop = Some(stop);
        let interrupt = || {
            let stop = stop.take();
            async move {
                match stop {
                    Some(stop) => drop(stop.await),
                    None => std::future::pending().await,
                }
            }
        };
        let Waited { outcome, abandoned } = wait_for_statement(
            session,
            async |session| perform(session, ask, &self.limits).await,
            self.limits.query_timeout_secs,
            interrupt,
            false,
        )
        .await;
        let lost = matches!(outcome, Err(DbError::Failed(DbFailure::Disconnected)));
        if abandoned || lost {
            // The statement nobody could stop still holds this connection,
            // and a lost one holds nothing: the next request opens another.
            self.session = None;
        } else if session.end_request().await.is_err() {
            self.session = None;
        }
        Ok(outcome?)
    }

    fn was_stopped(&self, error: &anyhow::Error) -> bool {
        matches!(
            error.downcast_ref(),
            Some(DbError::Failed(DbFailure::Interrupted { .. }))
        )
    }

    async fn close(mut self) {
        if let Some(session) = self.session.take() {
            session.close().await;
        }
        drop(self.tunnel);
    }
}

/// One request on the open session; the same calls the CLI makes.
async fn perform(
    session: &mut DbSession,
    ask: &DbAsk,
    limits: &DbLimits,
) -> Result<Answered, DbError> {
    match ask {
        DbAsk::Tables { after } => {
            let page = Page {
                after: after.clone(),
                limit: limits::DB_CALL.list_page,
            };
            let listing = session.tables(None, &page).await?;
            Ok(Answered::Listing {
                result: listing.result,
                next: listing.next,
            })
        }
        DbAsk::Describe { schema, table } => session
            .describe(Some(schema), table)
            .await
            .map(|rows| Answered::Rows(rows, None)),
        DbAsk::Preview { schema, table } => session
            .preview(Some(schema), table, &[], limits)
            .await
            .map(|rows| Answered::Rows(rows, None)),
        DbAsk::Query { sql } => session
            .query(sql, &[], limits)
            .await
            .map(|rows| Answered::Rows(rows, None)),
        DbAsk::Columns { tables } => {
            let mut columns = Vec::new();
            for (schema, table) in tables {
                columns.push(match session.describe(Some(schema), table).await {
                    Ok(described) => Ok(asked_columns(&described)),
                    // Of a table that this user may not read: the others are.
                    Err(error @ DbError::Rejected(_)) => Err(error.to_string()),
                    Err(error) => return Err(error),
                });
            }
            Ok(Answered::Columns(columns))
        }
    }
}

/// The columns of a `describe`, with the keys that say how the tables join.
fn asked_columns(described: &DbResult) -> Vec<AskedColumn> {
    let column = |row: &Vec<CellValue>| {
        let text = |name: &str| {
            let at = described.columns.iter().position(|c| c.name == name)?;
            row.get(at)?.as_str().map(str::to_owned)
        };
        let is_key = text("primary_key").as_deref() == Some("true");
        let key = is_key.then(|| "primary key".to_owned());
        let reference = text("references").map(|to| format!("references {to}"));
        let notes: Vec<_> = key.into_iter().chain(reference).collect();
        AskedColumn {
            name: text("column").unwrap_or_default(),
            data_type: text("declared_type"),
            note: (!notes.is_empty()).then(|| notes.join(" ")),
        }
    };
    described.rows.iter().map(column).collect()
}

/// The engine says the same of all of these, and an AI can correct the first two.
const BROKEN_VALUE: &str = "a value of a row cannot be converted to the type it is cast to \
                            (TRY_CAST gives NULL for it), or a function does not take it. \
                            Or else a row of a file is broken";

/// What an AI is told of a statement that failed. Nothing of a failure that is
/// not the statement's: it can name a host or a file.
fn statement_error(error: &anyhow::Error, sql: &str) -> Option<String> {
    match (error.downcast_ref(), error.downcast_ref()) {
        (Some(DbError::Rejected(server)), _) => {
            Some(describe_rejection(&server.code, &server.message, sql))
        }
        (Some(DbError::Invalid(invalid)), _) => Some(invalid.to_string()),
        (Some(DbError::Failed(failure)), _) => match failure {
            DbFailure::Timeout { .. }
            | DbFailure::UnsupportedType { .. }
            | DbFailure::UnreadableValue { .. } => Some(failure.to_string()),
            _ => None,
        },
        (_, Some(DataError::Sql(fault))) => Some(fault.to_string()),
        (_, Some(DataError::BrokenRow | DataError::Refused(_))) => Some(BROKEN_VALUE.into()),
        (_, Some(error @ (DataError::Engine(_) | DataError::Timeout(_)))) => {
            Some(error.to_string())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::ServerError;

    /// What an AI is told is of the statement: not a value of a row, and not
    /// where the database is.
    #[test]
    fn db_tui_a_question_repeats_no_value_and_no_place_of_an_error() {
        let refused = |code: &str, message: &str| {
            DbError::Rejected(ServerError {
                code: code.into(),
                message: message.into(),
                joinable: None,
            })
        };
        let sql = "SELECT note::int FROM orders";
        for (error, told) in [
            (
                refused("22P02", "invalid input syntax for type integer: \"secret\""),
                Some("SQLSTATE 22P02 (I leave out its text, which can repeat a value)"),
            ),
            (
                refused("42703", "column \"note\" does not exist"),
                Some("SQLSTATE 42703: column \"note\" does not exist"),
            ),
            (DbFailure::Disconnected.into(), None),
            (DbError::unreachable("db.example.com refused reader"), None),
        ] {
            assert_eq!(statement_error(&error.into(), sql).as_deref(), told);
        }
        let of_files = statement_error(&DataError::Engine("query").into(), sql);
        assert!(of_files.is_some_and(|told| told.contains("query")));
        // The engine says the same of a cast and of a broken row.
        for of_a_cast in [DataError::BrokenRow, DataError::Refused("query")] {
            let told = statement_error(&of_a_cast.into(), sql);
            assert!(told.is_some_and(|told| told.contains("TRY_CAST")));
        }
        let gone = DataError::S3Rejected("AccessDenied".into());
        assert_eq!(statement_error(&gone.into(), sql), None);
    }
}
