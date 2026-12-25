//! One connection to a PostgreSQL or MySQL server, for one statement.
//!
//! The read guard is a read-only transaction, the statement is prepared so the
//! server refuses a second one, and stopping it needs a second connection:
//! dropping the future leaves the server running the statement.
use super::change::{Count, Progress, Ran, Transaction, run_change};
use super::rows::{self, ColumnInfo};
pub use super::server_access::{ServerAccess, ServerPassword};
use super::server_parameters::{check_count, explain_refusal};
use super::{mysql_decode, postgres_decode};
use crate::adapters::config::DbEngine;
use crate::domain::functions::db_change::first_word;
use crate::domain::types::database::{
    DbEngineInfo, DbError, DbFailure, DbLimits, DbOutcome, DbResult, DbStatement,
    DbStatementResult, DbTransaction, InvalidDb, Quoting, ServerError, StatementEnd,
};
use futures_util::TryStreamExt;
use sqlx::mysql::MySqlConnection;
use sqlx::postgres::{PgConnection, PgTypeInfo};
use sqlx::{
    AssertSqlSafe, Column, Connection, Database, Either, Executor, Row, SqlSafeStr, Statement,
    TypeInfo,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(super) enum Wire {
    Postgres(Box<PgConnection>),
    MySql(Box<MySqlConnection>),
}

/// One body for both engines, where the statement and what is done with the
/// answer do not differ: `$connection` is the engine's connection and, in the
/// second form, `$db` its sqlx database, `$cell` its value decoder and
/// `$type_name` the name of a column's type. Where the engines differ the arms
/// are written out.
macro_rules! on_either_engine {
    ($wire:expr, |$connection:ident| $body:expr) => {
        match $wire {
            Wire::Postgres($connection) => $body,
            Wire::MySql($connection) => $body,
        }
    };
    ($wire:expr, |$connection:ident, $db:ident, $cell:ident, $type_name:ident| $body:expr) => {
        match $wire {
            Wire::Postgres($connection) => {
                type $db = sqlx::Postgres;
                let $cell = postgres_decode::cell;
                let $type_name = <PgTypeInfo as TypeInfo>::name;
                $body
            }
            Wire::MySql($connection) => {
                type $db = sqlx::MySql;
                let $cell = mysql_decode::cell;
                let $type_name = mysql_decode::type_name;
                $body
            }
        }
    };
}

impl Wire {
    /// A connection that cannot be closed cleanly has already given its rows,
    /// and the server drops it when the socket does.
    async fn close(self) {
        on_either_engine!(self, |connection| {
            let _ = connection.close().await;
        })
    }
}

pub struct ServerSession {
    pub(super) wire: Wire,
    pub(super) access: ServerAccess,
    version: String,
    /// The backend process (PostgreSQL) or connection (MySQL) running this
    /// session's statement, so another connection can stop it. Aurora DSQL
    /// has neither `pg_backend_pid` nor `pg_cancel_backend`, so it has none.
    backend: Option<i64>,
    /// Of a read as well: its guard is a transaction.
    progress: Progress,
    /// What the server counted behind the statement before, in a change under a
    /// bound.
    changes: Option<u64>,
    /// Set by the `Canceller` when the caller asked to stop. A server stops
    /// the statement it is running and knows nothing of the next one, and
    /// Aurora DSQL stops none, so the session reads this before each
    /// statement of a change and before its COMMIT.
    stop_asked: Arc<AtomicBool>,
}

/// Stops the statement of a session that is busy running it. It holds its own
/// copy of the access, because the session itself is borrowed by the statement.
#[derive(Clone)]
pub struct Canceller {
    access: ServerAccess,
    backend: Option<i64>,
    stop_asked: Arc<AtomicBool>,
}

impl ServerSession {
    pub async fn open(access: ServerAccess) -> Result<Self, DbError> {
        let mut wire = access.connect().await?;
        let introduced = introduce(&access, &mut wire);
        let (version, backend) = access.within_connect_timeout(introduced).await??;
        Ok(Self {
            wire,
            access,
            version,
            backend,
            progress: Progress::new(),
            changes: None,
            stop_asked: Arc::default(),
        })
    }

    pub fn engine(&self) -> DbEngineInfo {
        DbEngineInfo {
            name: self.access.database.engine.as_str().to_owned(),
            server_version: Some(self.version.clone()),
        }
    }

    /// How this engine writes an identifier kurama puts into SQL.
    fn quoting(&self) -> Quoting {
        quoting_of(self.access.database.engine)
    }

    pub fn canceller(&self) -> Canceller {
        Canceller {
            access: self.access.clone(),
            backend: self.backend,
            stop_asked: self.stop_asked.clone(),
        }
    }

    pub fn transaction(&self) -> DbTransaction {
        DbTransaction {
            read_only: true,
            isolation: Some(
                read_isolation(
                    self.access.database.engine,
                    self.access.database.aurora_dsql,
                )
                .to_owned(),
            ),
            outcome: self.progress.outcome,
        }
    }

    /// What failed a change whose ROLLBACK nobody waits for any longer.
    pub fn take_failure(&mut self) -> Option<DbError> {
        self.progress.failure.take()
    }

    pub async fn close(self) {
        self.wire.close().await;
    }

    /// Roll back the read guard of the request that just ran. The next read
    /// opens it again from the start, `SET SESSION TRANSACTION READ ONLY`
    /// included, so a statement that turned it off leaves nothing behind.
    pub async fn end_request(&mut self) -> Result<(), DbError> {
        if self.progress.outcome == DbOutcome::NotStarted {
            return Ok(());
        }
        let access = self.access.clone();
        let rolled_back = self.run("ROLLBACK".to_owned());
        access.within_connect_timeout(rolled_back).await??;
        self.progress.outcome = DbOutcome::NotStarted;
        Ok(())
    }

    /// Open the read guard. One guard covers exactly one statement of the
    /// caller's: a statement can turn the guard off, and there is no second
    /// one in this connection for it to profit from.
    async fn guard(&mut self, limits: &DbLimits) -> Result<(), DbError> {
        // Before the first statement: one that fails leaves the transaction
        // open too, and PostgreSQL refuses everything until it ends. However
        // it ends, a read-only transaction keeps nothing.
        self.progress.outcome = DbOutcome::RolledBack;
        let millis = server_limit_millis(limits.query_timeout_secs);
        let timeout = postgres_statement_timeout(self.access.database.aurora_dsql, millis);
        match &mut self.wire {
            Wire::Postgres(connection) => {
                for statement in std::iter::once("BEGIN READ ONLY".to_owned()).chain(timeout) {
                    connection
                        .execute(AssertSqlSafe(statement))
                        .await
                        .map_err(driver_error)?;
                }
            }
            Wire::MySql(connection) => {
                // A transaction alone does not stop DDL in MySQL: DDL commits
                // implicitly and then runs read-write. The session setting is
                // what refuses CREATE, DROP, TRUNCATE and INSERT.
                for statement in [
                    "SET SESSION TRANSACTION READ ONLY".to_owned(),
                    format!("SET SESSION max_execution_time = {millis}"),
                    "START TRANSACTION READ ONLY".to_owned(),
                ] {
                    connection
                        .execute(AssertSqlSafe(statement))
                        .await
                        .map_err(driver_error)?;
                }
            }
        }
        Ok(())
    }

    /// The caller's statement, inside the guard. A second statement is refused
    /// by the server at prepare time, which is why nothing splits it here.
    pub async fn query(
        &mut self,
        sql: &str,
        params: &[Option<String>],
        limits: &DbLimits,
    ) -> Result<DbResult, DbError> {
        self.guard(limits).await?;
        self.read(sql.to_owned(), params, limits).await
    }

    pub async fn preview(
        &mut self,
        schema: Option<&str>,
        table: &str,
        columns: &[String],
        limits: &DbLimits,
    ) -> Result<DbResult, DbError> {
        let sql = super::preview_sql(schema, table, columns, limits.max_rows, self.quoting());
        self.guard(limits).await?;
        self.read(sql, &[], limits).await
    }

    async fn read(
        &mut self,
        sql: String,
        params: &[Option<String>],
        limits: &DbLimits,
    ) -> Result<DbResult, DbError> {
        let columns = self
            .prepare(&sql, params.len(), StatementEnd::NeverRan)
            .await?;
        if columns.is_empty() && !self.names_columns_late(&sql) {
            return Err(InvalidDb::NoColumns.into());
        }
        let (result, _) = self.fetch(&sql, params, columns, limits, false).await?;
        Ok(result)
    }

    /// Whether the server names the columns of this statement only with its
    /// first row. What it is told by is a list: nothing refuses a `KILL` or a
    /// `SET GLOBAL` in a read-only transaction, so neither runs to be looked at.
    fn names_columns_late(&self, sql: &str) -> bool {
        const MYSQL: [&str; 5] = ["CHECKSUM", "DESC", "DESCRIBE", "EXPLAIN", "SHOW"];
        self.access.database.engine == DbEngine::Mysql
            && first_word(sql)
                .is_some_and(|word| MYSQL.iter().any(|late| word.eq_ignore_ascii_case(late)))
    }

    /// Run a prepared statement: its rows up to the bounds and, when it is read
    /// `to_the_end`, how many rows the server says it changed.
    async fn fetch(
        &mut self,
        sql: &str,
        params: &[Option<String>],
        columns: Vec<ColumnInfo>,
        limits: &DbLimits,
        to_the_end: bool,
    ) -> Result<(DbResult, u64), DbError> {
        on_either_engine!(&mut self.wire, |connection, Db, cell, type_name| {
            let mut query = sqlx::query::<Db>(AssertSqlSafe(sql.to_owned()));
            for param in params {
                query = query.bind(param.clone());
            }
            let answers = connection
                .fetch_many(query)
                .map_ok(|answer| answer.map_left(|done| done.rows_affected()))
                .map_err(driver_error);
            let name_columns =
                |row: &<Db as Database>::Row| named_columns(row.columns(), type_name);
            rows::read(answers, columns, name_columns, limits, cell, to_the_end).await
        })
    }

    /// Prepare the caller's statement and report the columns it returns.
    ///
    /// This is the only place a statement is prepared, and it always declares
    /// the parameters as text, because that is what they are. Preparing
    /// without them lets PostgreSQL infer a type from where the parameter is
    /// used -- `WHERE id = $1` becomes an integer -- and the text that then
    /// arrives is read as that type's binary form and refused as a malformed
    /// message. With the declaration the mismatch is what it really is,
    /// `operator does not exist: integer = text`, which names the missing cast.
    ///
    /// Preparing is also the guard against a second statement: the server
    /// refuses a string that is two, here, before any of it runs. And it says
    /// how many parameters the statement has, which have to be the ones given.
    ///
    /// A caller that asked to stop gets no statement to run: a cancel that
    /// finds nothing running stops nothing. The failure then says `stopped`.
    pub(super) async fn prepare(
        &mut self,
        sql: &str,
        parameters: usize,
        stopped: StatementEnd,
    ) -> Result<Vec<ColumnInfo>, DbError> {
        self.refuse_after_a_stop(stopped)?;
        // A kept statement has the columns its table had when it was new.
        on_either_engine!(&mut self.wire, |connection| connection
            .clear_cached_statements()
            .await
            .map_err(driver_error))?;
        let engine = self.access.database.engine;
        let statement = sql;
        let sql = AssertSqlSafe(sql.to_owned()).into_sql_str();
        let refused = |error| explain_refusal(engine, statement, parameters, driver_error(error));
        let (columns, described) = match &mut self.wire {
            Wire::Postgres(connection) => {
                let text = <String as sqlx::Type<sqlx::Postgres>>::type_info();
                let prepared = <&mut PgConnection as Executor>::prepare_with(
                    &mut **connection,
                    sql,
                    &vec![text; parameters],
                )
                .await
                .map_err(refused)?;
                (
                    named_columns(prepared.columns(), TypeInfo::name),
                    described_parameters(&prepared),
                )
            }
            Wire::MySql(connection) => {
                // MySQL infers nothing from where a parameter is used, so it
                // needs no declaration of their types.
                let prepared = <&mut MySqlConnection as Executor>::prepare(&mut **connection, sql)
                    .await
                    .map_err(refused)?;
                (
                    named_columns(prepared.columns(), mysql_decode::type_name),
                    described_parameters(&prepared),
                )
            }
        };
        self.refuse_after_a_stop(stopped)?;
        check_count(engine, statement, described, parameters)?;
        Ok(columns)
    }

    /// Every statement of one change, in one read-write transaction.
    /// [`Self::transaction`] says what became of it, also when this fails.
    pub async fn execute(
        &mut self,
        statements: &[DbStatement],
        limits: &DbLimits,
        commit: bool,
        max_affected_rows: Option<u64>,
    ) -> Result<Vec<DbStatementResult>, DbError> {
        run_change(self, statements, limits, commit, max_affected_rows).await
    }

    /// A caller that asked to stop gets no further statement, whether or not
    /// the server could be told. `prepare` asks last of all, so nothing comes
    /// between it and the statement.
    ///
    /// A statement of a change that ran before this is over, and nothing here
    /// says the database stopped it -- on Aurora DSQL nothing could -- so what
    /// the failure of a change names is the rollback that follows it.
    fn refuse_after_a_stop(&self, end: StatementEnd) -> Result<(), DbError> {
        if stop_was_asked(&self.stop_asked) {
            return Err(DbFailure::Interrupted { end }.into());
        }
        Ok(())
    }

    /// The rows this connection changed, whatever changed them. The answer to a
    /// statement leaves out those of a WITH, a reference, a trigger or a
    /// function. Always 0 where the server keeps no such count.
    async fn changes_so_far(&mut self) -> Result<u64, DbError> {
        let Wire::Postgres(connection) = &mut self.wire else {
            return Ok(0);
        };
        // Not prepared, which is a second round trip.
        let row = connection.fetch_one(POSTGRES_CHANGES_SO_FAR).await;
        let changes: i64 = row.and_then(|row| row.try_get(0)).map_err(driver_error)?;
        Ok(changes.unsigned_abs())
    }

    /// One statement kurama wrote itself, with nothing to return.
    async fn run(&mut self, sql: String) -> Result<(), DbError> {
        on_either_engine!(&mut self.wire, |connection| connection
            .execute(AssertSqlSafe(sql))
            .await
            .map(|_| ())
            .map_err(driver_error))
    }
}

impl Transaction for ServerSession {
    fn progress(&mut self) -> &mut Progress {
        &mut self.progress
    }

    fn stop_was_asked(&self) -> bool {
        stop_was_asked(&self.stop_asked)
    }

    async fn begin(&mut self, limits: &DbLimits) -> Result<(), DbError> {
        // Before the first word, whose answer may never come.
        self.progress.outcome = DbOutcome::NotCommitted;
        self.changes = None;
        let millis = server_limit_millis(limits.query_timeout_secs);
        let start: Vec<String> = match self.access.database.engine {
            DbEngine::Postgresql => std::iter::once("BEGIN".to_owned())
                .chain(postgres_statement_timeout(
                    self.access.database.aurora_dsql,
                    millis,
                ))
                .collect(),
            // `max_execution_time` bounds read-only SELECTs only, so it is
            // not sent here: it would read as a guard on the write and be
            // none. What a long write really waits for is a lock, and that
            // has its own bound. Ending the statement itself is the client
            // deadline and the cancel from the second connection.
            DbEngine::Mysql | DbEngine::Sqlite => vec![
                format!(
                    "SET SESSION innodb_lock_wait_timeout = {}",
                    limits.query_timeout_secs.max(1)
                ),
                // DDL ends the transaction. What follows it is then in the
                // next one, and not committed statement by statement.
                "SET SESSION autocommit = 0".to_owned(),
                "START TRANSACTION".to_owned(),
            ],
        };
        for statement in start {
            self.run(statement).await?;
        }
        Ok(())
    }

    async fn run_statement(
        &mut self,
        statement: &DbStatement,
        limits: &DbLimits,
        count: Count,
    ) -> Result<Ran, DbError> {
        let database = &self.access.database;
        let counts =
            count != Count::Nothing && counts_changes(database.engine, database.aurora_dsql);
        let before = match self.changes {
            None if counts => self.changes_so_far().await?,
            known => known.unwrap_or(0),
        };
        let (sql, params) = (&statement.sql, &statement.params);
        let columns = self
            .prepare(sql, params.len(), StatementEnd::NotCommitted)
            .await?;
        let (result, mut rows_affected) = self.fetch(sql, params, columns, limits, true).await?;
        if first_word(sql).is_some_and(|word| word.eq_ignore_ascii_case("SELECT")) {
            // PostgreSQL answers with the number of rows it returned.
            rows_affected = 0;
        }
        let counted = if counts {
            if count == Count::Rest {
                // The deferred triggers, which would run at the COMMIT, where
                // nothing counts any more. Not after each statement: the first
                // of two rows that refer to each other needs the second one.
                self.refuse_after_a_stop(StatementEnd::NotCommitted)?;
                self.run("SET CONSTRAINTS ALL IMMEDIATE".to_owned()).await?;
            }
            let after = self.changes_so_far().await?;
            self.changes = Some(after);
            // A table that is dropped takes its count with it.
            after.saturating_sub(before)
        } else {
            0
        };
        Ok(Ran {
            result,
            rows_affected,
            reached: rows_affected.max(counted),
        })
    }

    async fn commit(&mut self) -> Result<(), DbError> {
        self.run("COMMIT".to_owned()).await
    }

    async fn roll_back(&mut self) -> Result<(), DbError> {
        self.run("ROLLBACK".to_owned()).await
    }
}

/// The version of the server, and what another connection stops this one by.
async fn introduce(
    access: &ServerAccess,
    wire: &mut Wire,
) -> Result<(String, Option<i64>), DbError> {
    match wire {
        Wire::Postgres(connection) => {
            let version = sqlx::query_scalar("SHOW server_version")
                .fetch_one(&mut **connection)
                .await
                .map_err(driver_error)?;
            if !reads_backend_pid(access.database.aurora_dsql) {
                return Ok((version, None));
            }
            let backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut **connection)
                .await
                .map_err(driver_error)?;
            Ok((version, Some(backend as i64)))
        }
        Wire::MySql(connection) => {
            let version = sqlx::query_scalar("SELECT VERSION()")
                .fetch_one(&mut **connection)
                .await
                .map_err(driver_error)?;
            let backend: u64 = sqlx::query_scalar("SELECT CONNECTION_ID()")
                .fetch_one(&mut **connection)
                .await
                .map_err(driver_error)?;
            Ok((version, Some(backend as i64)))
        }
    }
}

impl Canceller {
    /// How long the server has for the statement once a stop was asked.
    pub fn patience(&self) -> Duration {
        Duration::from_secs(self.access.database.connect_timeout_secs)
    }

    /// Forget an earlier stop, before the session runs its next request.
    pub fn rearm(&self) {
        self.stop_asked.store(false, Ordering::Relaxed);
    }

    /// Stop the statement from a second connection. Dropping the first future
    /// does not reach the server; this does, or says it did not: also when the
    /// server has not answered within the time a connection may take.
    pub async fn cancel(&self) -> bool {
        // First, and whatever follows: the session sends nothing more.
        self.stop_asked.store(true, Ordering::Relaxed);
        self.access
            .within_connect_timeout(self.tell_the_server())
            .await
            .unwrap_or(false)
    }

    async fn tell_the_server(&self) -> bool {
        // Nothing to name the statement by is nothing to stop it with, and
        // saying so is the answer: the caller reports a stop nobody confirmed.
        let Some(backend) = self.backend else {
            return false;
        };
        let Ok(mut wire) = self.access.connect().await else {
            return false;
        };
        let stopped = match &mut wire {
            // `false` is PostgreSQL saying it could not signal the backend:
            // the statement ran, and the stop did not happen.
            Wire::Postgres(connection) => {
                sqlx::query_scalar::<_, bool>("SELECT pg_cancel_backend($1)")
                    .bind(backend as i32)
                    .fetch_one(&mut **connection)
                    .await
                    .is_ok_and(|signalled| signalled)
            }
            Wire::MySql(connection) => sqlx::query(AssertSqlSafe(format!("KILL QUERY {backend}")))
                .execute(&mut **connection)
                .await
                .is_ok(),
        };
        wire.close().await;
        stopped
    }
}

fn stop_was_asked(flag: &AtomicBool) -> bool {
    flag.load(Ordering::Relaxed)
}

/// Whether the session can name its backend for a later cancel. Aurora DSQL
/// has neither `pg_backend_pid` nor `pg_cancel_backend` (0A000 for each).
fn reads_backend_pid(aurora_dsql: bool) -> bool {
    !aurora_dsql
}

/// The isolation level the read guard runs at, which the envelope reports.
fn read_isolation(engine: DbEngine, aurora_dsql: bool) -> &'static str {
    match engine {
        // The one level Aurora DSQL has.
        DbEngine::Postgresql if aurora_dsql => "repeatable read",
        DbEngine::Postgresql => "read committed",
        DbEngine::Mysql | DbEngine::Sqlite => "repeatable read",
    }
}

/// The server's own limit on a statement, in milliseconds: a backstop for a
/// client that went away, one second after the client's deadline so that the
/// deadline is what ends a statement, and a cancel is what stops it.
fn server_limit_millis(timeout_secs: u64) -> u64 {
    timeout_secs.saturating_add(1).saturating_mul(1000)
}

/// The rows of user tables this connection changed. It grows with the session,
/// and nothing resets it in a transaction.
const POSTGRES_CHANGES_SO_FAR: &str = "\
    SELECT coalesce(sum(n_tup_ins + n_tup_upd + n_tup_del), 0)::bigint \
    FROM pg_catalog.pg_stat_xact_user_tables";

/// Whether the server counts the rows a statement changed through others.
/// Whether Aurora DSQL does is not known, and a statement it refuses would fail
/// every change under a bound.
fn counts_changes(engine: DbEngine, aurora_dsql: bool) -> bool {
    engine == DbEngine::Postgresql && !aurora_dsql
}

/// The server-side deadline of one PostgreSQL transaction. Aurora DSQL refuses
/// the setting (0A000), which would fail every call before its statement ran.
fn postgres_statement_timeout(aurora_dsql: bool, millis: u64) -> Option<String> {
    (!aurora_dsql).then(|| format!("SET LOCAL statement_timeout = {millis}"))
}

/// How this engine writes an identifier kurama puts into SQL.
///
/// A free function so the gate can check it: MySQL had PostgreSQL's quote for
/// a while, which made `--preview` a syntax error on every MySQL table, and
/// only a real server said so -- a test that needs Docker, outside the gate.
fn quoting_of(engine: DbEngine) -> Quoting {
    // No catch-all: an engine added here has to say which quote it reads,
    // because the wrong one is a syntax error.
    match engine {
        DbEngine::Mysql => Quoting::MySql,
        DbEngine::Postgresql | DbEngine::Sqlite => Quoting::Ansi,
    }
}

fn named_columns<C: Column>(
    columns: &[C],
    type_name: fn(&<C::Database as Database>::TypeInfo) -> &str,
) -> Vec<ColumnInfo> {
    let named = columns.iter().map(|column| ColumnInfo {
        name: column.name().to_owned(),
        data_type: Some(type_name(column.type_info()).to_owned()),
    });
    named.collect()
}

/// How many parameters the server says a prepared statement has.
fn described_parameters(prepared: &impl Statement) -> usize {
    match prepared.parameters() {
        Some(Either::Left(types)) => types.len(),
        Some(Either::Right(count)) => count,
        None => 0,
    }
}

/// The server is the one saying it, so this is the one end that is confirmed.
const STOPPED: DbFailure = DbFailure::Interrupted {
    end: StatementEnd::Stopped,
};

/// What only the number of a MySQL error says: its SQLSTATE is `HY000`, which
/// means everything else too.
fn mysql_failure(number: u16) -> Option<DbFailure> {
    match number {
        // A KILL, and `max_execution_time`.
        1317 | 3024 => Some(STOPPED),
        // A client's own numbers for a connection that ended. A pooler answers
        // with them where it lost the server.
        2006 | 2013 => Some(DbFailure::Disconnected),
        _ => None,
    }
}

/// A failure while the connection was open.
pub(super) fn driver_error(error: sqlx::Error) -> DbError {
    if let sqlx::Error::Database(database) = &error {
        let mysql = database.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>();
        if let Some(known) = mysql.and_then(|mysql| mysql_failure(mysql.number())) {
            return known.into();
        }
        let code = database
            .code()
            .map(|code| code.into_owned())
            .unwrap_or_default();
        // PostgreSQL stopped the statement: by `statement_timeout`, or by the
        // cancel from the second connection.
        if code == "57014" {
            return STOPPED.into();
        }
        return DbError::Rejected(ServerError::new(code, database.message()));
    }
    DbFailure::Disconnected.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_mysql_numbers_say_what_its_sqlstate_does_not() {
        for stopped in [1317, 3024] {
            assert!(matches!(
                mysql_failure(stopped),
                Some(DbFailure::Interrupted {
                    end: StatementEnd::Stopped
                })
            ));
        }
        for lost in [2006, 2013] {
            assert!(matches!(mysql_failure(lost), Some(DbFailure::Disconnected)));
        }
        assert!(mysql_failure(1064).is_none());
    }

    use crate::adapters::config::DbAuth;
    use crate::adapters::config::{DbTls, ServerDatabase};
    use crate::adapters::database::qualified;
    use crate::adapters::database::server_access::takes_cleartext_token;
    use crate::domain::types::{DbUser, SecretRef};
    use base64::Engine as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn access(host: &str) -> ServerAccess {
        ServerAccess {
            database: ServerDatabase {
                engine: DbEngine::Postgresql,
                host: host.to_owned(),
                port: 5432,
                database: "postgres".into(),
                username: DbUser::Named("admin".into()),
                auth: DbAuth::Password(SecretRef::OnePassword("op://Agent/db/password".into())),
                tls: DbTls::VerifyFull,
                ca_file: None,
                connect_timeout_secs: 1,
                allow_write: false,
                tunnel: None,
                limits: DbLimits::default(),
                aurora_dsql: crate::domain::functions::signing_target::names_aurora_dsql(host),
            },
            // Nothing listens here, so a test that connects fails.
            tunnel_port: Some(1),
            username: "admin".into(),
            password: ServerPassword::Fixed("unused".into()),
        }
    }

    /// The server's own limit is a backstop for a client that went away. Were
    /// it the same as `--timeout`, it would race the client deadline: the
    /// engine would stop the statement first, no cancel would be sent, the
    /// failure would read as an interrupt, and MySQL's `SLEEP()` would answer
    /// with a row. One second later, the deadline is always the one that ends it.
    #[test]
    fn db_server_limit_ends_after_the_client_deadline() {
        assert_eq!(server_limit_millis(1), 2000);
        assert_eq!(server_limit_millis(86_400), 86_401_000);
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/adapters/database/server.rs"),
        )
        .expect("this file");
        let production = &source[..source.find("#[cfg(test)]").expect("the tests")];
        // Both the read guard and a change take the limit from it.
        assert_eq!(
            production
                .matches("server_limit_millis(limits.query_timeout_secs)")
                .count(),
            2,
            "every server limit is set through server_limit_millis"
        );
        assert!(!production.contains("query_timeout_secs.saturating_mul(1000)"));
    }

    /// Measured against a real cluster on 2026-09-21: Aurora DSQL answers
    /// 0A000 to `SET LOCAL statement_timeout`, `pg_backend_pid()` and
    /// `pg_cancel_backend()`, and the first of them failed every call.
    #[test]
    fn db_server_sends_aurora_dsql_no_setting_it_refuses() {
        assert_eq!(postgres_statement_timeout(true, 2000), None);
        assert_eq!(
            postgres_statement_timeout(false, 2000).as_deref(),
            Some("SET LOCAL statement_timeout = 2000")
        );
        assert!(!counts_changes(DbEngine::Postgresql, true));
        assert!(counts_changes(DbEngine::Postgresql, false));
        assert!(!reads_backend_pid(true));
        assert!(reads_backend_pid(false));
        // The one level DSQL has, and what the envelope says of the others.
        assert_eq!(
            read_isolation(DbEngine::Postgresql, true),
            "repeatable read"
        );
        assert_eq!(
            read_isolation(DbEngine::Postgresql, false),
            "read committed"
        );
        assert_eq!(read_isolation(DbEngine::Mysql, false), "repeatable read");
    }

    /// The cleartext plugin hands the password to whoever asks for it, so it
    /// is on for the one user that has to send a token that way.
    #[test]
    fn db_server_offers_the_cleartext_plugin_to_an_iam_user_only() {
        let iam = DbAuth::Iam(crate::adapters::config::IamSection {
            aws_profile: "dev".into(),
            region: None,
        });
        assert!(takes_cleartext_token(&iam));
        assert!(!takes_cleartext_token(&access("db").database.auth));
    }

    /// A stop the server cannot be told about -- Aurora DSQL has no cancel --
    /// still has to keep a change from being committed: the session reads the
    /// flag the canceller sets.
    #[tokio::test]
    async fn db_server_that_cannot_be_told_to_stop_still_stops_the_session() {
        let canceller = Canceller {
            access: access("abcdefghijklmnopqrst.dsql.ap-northeast-1.on.aws"),
            backend: None,
            stop_asked: Arc::default(),
        };
        assert!(!stop_was_asked(&canceller.stop_asked));
        assert!(!canceller.cancel().await, "nothing confirmed the stop");
        assert!(stop_was_asked(&canceller.stop_asked));
        // The explorer keeps the session, so the next request forgets it.
        canceller.rearm();
        assert!(!stop_was_asked(&canceller.stop_asked));
    }

    #[tokio::test]
    async fn db_server_without_a_backend_to_name_opens_no_connection_to_stop_it() {
        // A listener, so an attempt to connect is seen instead of refused:
        // a refused connection answers `false` as well.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut access = access("abcdefghijklmnopqrst.dsql.ap-northeast-1.on.aws");
        access.tunnel_port = Some(listener.local_addr().unwrap().port());
        let named = Canceller {
            access: access.clone(),
            backend: Some(1),
            stop_asked: Arc::default(),
        };
        let unnamed = Canceller {
            access,
            backend: None,
            stop_asked: Arc::default(),
        };
        async fn knocked(listener: &tokio::net::TcpListener) -> bool {
            tokio::time::timeout(Duration::from_millis(200), listener.accept())
                .await
                .is_ok()
        }
        assert!(!unnamed.cancel().await);
        assert!(!knocked(&listener).await, "it connected to stop nothing");
        // The same listener does see the canceller that has a backend to name.
        // Its connection is dropped at once, which is a stop nobody confirmed.
        let (stopped, seen) = tokio::join!(named.cancel(), async {
            let seen = knocked(&listener).await;
            drop(listener);
            seen
        });
        assert!(!stopped && seen);
    }

    /// The connection that stops a statement checks the server the way the
    /// first one did: a certificate for another host ends it at the handshake.
    #[tokio::test]
    async fn db_server_cancel_verifies_the_configured_host_name() {
        for (named, accepted) in [("db.example.com", true), ("other.example.com", false)] {
            let certified = rcgen::generate_simple_self_signed(vec![named.to_owned()]).unwrap();
            let certificate = certified.cert.der();
            let ca_file = tempfile::NamedTempFile::new().unwrap();
            let encoded = base64::engine::general_purpose::STANDARD.encode(certificate);
            std::fs::write(
                &ca_file,
                format!("-----BEGIN CERTIFICATE-----\n{encoded}\n-----END CERTIFICATE-----\n"),
            )
            .unwrap();
            let key = rustls::pki_types::PrivateKeyDer::Pkcs8(
                certified.signing_key.serialize_der().into(),
            );
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let server = rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![certificate.clone()], key)
                .unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut access = access("db.example.com");
            access.tunnel_port = Some(listener.local_addr().unwrap().port());
            access.database.ca_file = Some(ca_file.path().into());
            let canceller = Canceller {
                access,
                backend: Some(1),
                stop_asked: Arc::default(),
            };
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                stream.read_exact(&mut [0; 8]).await.unwrap(); // SSLRequest
                stream.write_all(b"S").await.unwrap();
                acceptor.accept(stream).await.is_ok()
            });
            assert!(!canceller.cancel().await, "nobody confirmed a stop");
            // The client has given up, so a server still waiting saw no login.
            server.abort();
            let handshake = server.await.is_ok_and(|completed| completed);
            assert_eq!(handshake, accepted, "{named}");
        }
    }

    /// What the two engines disagree about in the SQL kurama writes, checked
    /// where no Docker is needed.
    ///
    /// `tests/real_db.rs` covers these against real servers and is outside the
    /// gate, so a regression in either of them passed `cargo xtask check`.
    #[test]
    fn db_server_quotes_each_engine_the_way_it_reads_identifiers() {
        assert_eq!(quoting_of(DbEngine::Mysql), Quoting::MySql);
        assert_eq!(quoting_of(DbEngine::Postgresql), Quoting::Ansi);
        assert_eq!(
            qualified(Some("app"), "orders", quoting_of(DbEngine::Mysql)),
            "`app`.`orders`"
        );
        assert_eq!(
            qualified(Some("public"), "orders", quoting_of(DbEngine::Postgresql)),
            "\"public\".\"orders\""
        );
        assert_eq!(
            qualified(None, "orders", quoting_of(DbEngine::Mysql)),
            "`orders`"
        );
        // The quote of each engine closes only when it is doubled.
        assert_eq!(
            qualified(None, "a`; DROP TABLE t --", quoting_of(DbEngine::Mysql)),
            "`a``; DROP TABLE t --`"
        );
    }

    /// A prepared statement declares its parameters as text. Preparing a
    /// second time, to learn the column names, dropped those declarations:
    /// PostgreSQL then inferred each parameter's type from where it was used
    /// and refused the text that arrived. `tests/architecture/` keeps the
    /// preparing in one place; this keeps that one place declaring.
    #[test]
    fn db_server_declares_every_parameter_it_prepares() {
        let prepare = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src/adapters/database/server.rs"),
        )
        .expect("this file");
        let body = prepare
            .split("async fn prepare(")
            .nth(1)
            .expect("ServerSession::prepare");
        let body = &body[..body.find("\n    }\n").expect("the end of prepare")];
        assert!(
            body.contains("parameters") && body.contains("text"),
            "prepare declares the parameter types it sends:\n{body}"
        );
    }
}
