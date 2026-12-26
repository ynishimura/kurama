//! Database CLI: resolve the database, open one connection for one statement,
//! and publish one bounded result.
use super::db_command::DbCommand;
use super::db_render::print_result;
use crate::adapters::aws::ssm_tunnel::OpenTunnel;
use crate::adapters::config::{Config, DbConnection, DbEngine};
use crate::adapters::database::{DbSession, Listing, Page};
use crate::domain::functions::approval_question::ask_to_commit;
use crate::domain::functions::db_change::check_change;
use crate::domain::functions::found_file::is_sqlite_path;
use crate::domain::types::database::{
    CursorTarget, DbCursor, DbEngineInfo, DbError, DbFailure, DbKind, DbLimits, DbMeta,
    DbNextAction, DbOperation, DbOutcome, DbOutput, DbRequest, DbResult, DbStatementResult,
    DbStopReason, InvalidDb,
};
use crate::shell::agent_policy::{AgentPolicyDenied, is_agent_run};
use crate::shell::approval::ask_person;
use crate::shell::db_connection::{Waited, open_target, resolve, wait_for_statement};
use crate::shell::way_out::{catch_interrupts, stop_catching_interrupts};
use std::time::Instant;

pub async fn run(command: DbCommand, config: Config) -> anyhow::Result<()> {
    // An agent or a pipe gets the usage error instead of a blank screen.
    if command.names_nothing_to_run() && crate::shell::tui::terminal::supports_tui() {
        let connection = resolve(&command.database, &config)?;
        return crate::shell::tui::database::handle_db_explorer(
            &command.database,
            connection,
            &config,
        )
        .await;
    }
    let request = command.read_request()?;
    note_sql(&request);
    let connection = resolve(&command.database, &config)?;
    // The document calls a SQLite file `ad-hoc`, but two files are two
    // listings: the cursor binds to the database, never to the display name.
    let (target, cursor_target) = if is_sqlite_path(&command.database) {
        (
            "ad-hoc".to_owned(),
            CursorTarget::new(&connection.database()),
        )
    } else {
        (
            command.database.clone(),
            CursorTarget::new(&command.database),
        )
    };
    let operation = request.operation();
    let limits = request.limits(connection.limits());
    // A write is refused by the configuration before anything is opened, so a
    // database nobody meant to change is never even connected to.
    if operation.writes() {
        if !connection.allow_write() {
            return Err(DbError::from(InvalidDb::WriteNotAllowed).into());
        }
        if command.commit.is_none() {
            return Err(DbError::from(InvalidDb::CommitOrRollbackRequired).into());
        }
        // Before the policy below: a change it lets through as rolled back
        // has to be one.
        if let Some(write) = request.execute() {
            let is_mysql = connection.engine() == DbEngine::Mysql;
            let commit = command.commit == Some(true);
            let is_bounded = limits.max_affected_rows.is_some();
            check_change(&write.statements, commit, is_mysql, is_bounded).map_err(DbError::from)?;
        }
        // `allow_write` is the database's permission; keeping an agent's
        // change also needs a person's.
        if let Some(write) = request.execute()
            && command.commit == Some(true)
            && !command.dry_run
            && is_agent_run()
        {
            let place = match connection.host() {
                Some(host) => format!("{} at {host}", connection.database()),
                None => connection.database(),
            };
            let question = ask_to_commit(&command.database, &place, &write.statements);
            AgentPolicyDenied::new(
                "db --commit",
                "an agent's change is rolled back unless a person agrees to keep it",
            )
            .unless_approved(ask_person, question.as_deref())?;
        }
    } else if command.commit.is_some() {
        return Err(DbError::from(InvalidDb::ExecuteOptionsOnly).into());
    }
    let mut output = DbOutput {
        schema_version: 1,
        kind: DbKind::Db,
        operation,
        target: target.clone(),
        meta: DbMeta::planned(
            operation,
            limits.clone(),
            planned_engine(&connection),
            connection.database(),
            connection.host(),
        ),
        dry_run: None,
        result: None,
        statements: None,
        elapsed_ms: None,
    };
    if command.dry_run {
        output.dry_run = Some(true);
        return publish(&output, &command, None);
    }
    // The cursor binds to this database and this listing before a connection
    // is opened: a cursor from another sequence names rows that are not here.
    let page = match request.args().cursor.as_deref() {
        Some(cursor) => Some(DbCursor::decode(cursor, &cursor_target, operation)?),
        None => None,
    };

    let start = Instant::now();
    // Every secret is resolved before a socket is opened, so a 1Password
    // prompt that nobody answers cannot be mistaken for an unreachable server.
    let (opened, tunnel) = open_target(&connection, &config).await?;
    output.meta.tunnel = tunnel.as_ref().map(OpenTunnel::reported);
    let mut session = DbSession::open(opened, &limits, operation.writes()).await?;
    output.meta.engine = session.engine();
    // Until here Ctrl-C ends the process, whatever it waits for. A statement
    // is stopped in the database and reported.
    let Waited { outcome, abandoned } = wait_for_statement(
        &mut session,
        async |session| {
            let commit = command.commit == Some(true);
            execute(session, &request, &limits, page, commit).await
        },
        limits.query_timeout_secs,
        catch_interrupts,
        operation.writes(),
    )
    .await;
    output.meta.transaction = session.transaction();
    output.meta.transaction.read_only = !operation.writes();
    if abandoned {
        // The statement still holds the connection, so there is nothing to
        // say goodbye on: the socket closes with the session.
        drop(session);
    } else {
        session.close().await;
    }
    drop(tunnel);
    // Ctrl-C ends a filter too, unless nothing would say what a change did.
    if !operation.writes() {
        stop_catching_interrupts();
    }
    output.elapsed_ms = Some(start.elapsed().as_millis() as u64);
    output.meta.observed_at = Some(crate::adapters::clock::now().to_rfc3339());
    let run = match outcome {
        Ok(run) => run,
        Err(error) => {
            // What a change left behind is an answer, also when it failed: a
            // caller can tell "nothing was kept" from "nobody knows".
            if operation.writes() {
                let _ = print_result(&output, command.json);
            }
            return Err(match operation {
                DbOperation::Query if is_sqlite_path(&command.database) => {
                    error.in_a_query_of(&command.database)
                }
                _ => error,
            }
            .into());
        }
    };
    let cut = record_run(&mut output, run, &cursor_target, operation);
    publish(&output, &command, cut)
}

/// Put what the call produced into the envelope with the advice it calls for,
/// and give the failure of one that is partial.
fn record_run(
    output: &mut DbOutput,
    run: DbRun,
    cursor_target: &CursorTarget,
    operation: DbOperation,
) -> Option<DbFailure> {
    // A read and a write report different things, so each arm builds its own
    // half of the envelope: neither can be left holding the other's.
    let incomplete = match run {
        DbRun::Read { result, next } => {
            output.meta.returned_rows = Some(result.row_count);
            output.meta.returned_result_bytes = Some(result.result_bytes);
            output.meta.next_cursor =
                next.map(|key| DbCursor::new(cursor_target, operation, key).encode());
            if output.meta.next_cursor.is_some() {
                output.meta.next_actions.push(DbNextAction {
                    kind: DbKind::Db,
                    operation,
                    message:
                        "More rows remain; pass meta.next_cursor to --cursor for the next page."
                            .into(),
                });
            }
            // A preview that filled its window is a window, not a failure. Any
            // other truncation means the answer is not the whole answer.
            let incomplete = result.truncated()
                && !(operation == DbOperation::Preview
                    && result.stop_reason() == Some(DbStopReason::MaxRows));
            if result.truncated() && !incomplete {
                output.meta.next_actions.push(DbNextAction {
                    kind: DbKind::Db,
                    operation: DbOperation::Query,
                    message: "The preview stopped at max_rows; use --query with a narrower statement for the rest.".into(),
                });
            }
            output.result = Some(result);
            incomplete
        }
        DbRun::Written(statements) => {
            // A write reports its statements, so the row counts of one result
            // table would name nothing.
            output.meta.returned_rows = None;
            output.meta.returned_result_bytes = None;
            // A cut `RETURNING` is as partial as a cut read: the change was
            // made, and what came back is not all of what it changed.
            let incomplete = statements
                .iter()
                .any(|statement| statement.result.as_ref().is_some_and(DbResult::truncated));
            output.statements = Some(statements);
            incomplete
        }
    };
    if !incomplete {
        return None;
    }
    let (failure, message) = if output.meta.transaction.outcome == DbOutcome::Committed {
        (
            DbFailure::ReturnedRowsCut,
            "The change was committed: do not run it again. Read the rows it changed with --query.",
        )
    } else {
        (
            DbFailure::Incomplete,
            "Narrow the statement or raise --max-rows / --max-result-bytes; there is no continuation cursor for a statement.",
        )
    };
    output.meta.next_actions.push(DbNextAction {
        kind: DbKind::Db,
        operation: DbOperation::Query,
        message: message.into(),
    });
    Some(failure)
}

/// Print exactly one document, and fail with what `cut` the result it holds.
fn publish(output: &DbOutput, command: &DbCommand, cut: Option<DbFailure>) -> anyhow::Result<()> {
    let printed = print_result(output, command.json);
    if let Some(cut) = cut {
        return Err(DbError::Failed(cut).into());
    }
    Ok(printed?)
}

/// What one call produced. A read and a write report different shapes, so
/// this is one enum rather than a returned result next to an out parameter:
/// a dummy result stood in for a write's, and the post-processing written for
/// a read then read the dummy's bounds instead of the write's.
enum DbRun {
    Read {
        result: DbResult,
        /// The key the next page of this listing starts after.
        next: Option<(String, String)>,
    },
    Written(Vec<DbStatementResult>),
}

/// The one operation this call runs.
async fn execute(
    session: &mut DbSession,
    request: &DbRequest,
    limits: &DbLimits,
    page: Option<(String, String)>,
    commit: bool,
) -> Result<DbRun, DbError> {
    if let Some(write) = request.execute() {
        return session
            .execute(&write.statements, limits, commit, limits.max_affected_rows)
            .await
            .map(DbRun::Written);
    }
    let args = request.args();
    let page = Page {
        after: page,
        limit: request.list_limit(),
    };
    let rows = |result: DbResult| DbRun::Read { result, next: None };
    let listed = |listing: Listing| DbRun::Read {
        result: listing.result,
        next: listing.next,
    };
    match request {
        DbRequest::Schemas(_) => session.schemas(&page).await.map(listed),
        DbRequest::Tables(_) => session
            .tables(args.schema.as_deref(), &page)
            .await
            .map(listed),
        DbRequest::Describe(_) => session
            .describe(args.schema.as_deref(), table(args)?)
            .await
            .map(rows),
        DbRequest::Preview(_) => session
            .preview(args.schema.as_deref(), table(args)?, &args.columns, limits)
            .await
            .map(rows),
        DbRequest::Query(_) => {
            let sql = args.sql.as_deref().ok_or(InvalidDb::QuerySqlRequired)?;
            session.query(sql, &args.params, limits).await.map(rows)
        }
        // Handled before this match, because a write reports statements.
        DbRequest::Execute(_) => Err(InvalidDb::CommitOrRollbackRequired.into()),
    }
}

fn table(args: &crate::domain::types::database::DbArgs) -> Result<&str, DbError> {
    args.table
        .as_deref()
        .ok_or_else(|| InvalidDb::TableRequired.into())
}

/// What is known about the engine before a connection reports its version.
fn planned_engine(connection: &DbConnection) -> DbEngineInfo {
    DbEngineInfo {
        name: connection.engine().as_str().to_owned(),
        server_version: None,
    }
}

/// The SQL of a query or a change, for the audit log's fingerprint; a
/// listing has none.
fn note_sql(request: &DbRequest) {
    let sql = match request.execute() {
        Some(execute) => Some(
            execute
                .statements
                .iter()
                .map(|statement| statement.sql.as_str())
                .collect::<Vec<_>>()
                .join(";\n"),
        ),
        None => request.args().sql.clone(),
    };
    if let Some(sql) = sql {
        crate::shell::audit::note_sql(&sql);
    }
}
