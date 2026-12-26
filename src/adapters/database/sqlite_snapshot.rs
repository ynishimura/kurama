//! The tables of a SQLite file as they are at one moment, to copy them into
//! another engine: which there are, what a column holds, and the rows.
use super::sqlite::{connect, driver_error};
use super::sqlite_names::TABLE_NAMES;
use crate::domain::functions::declared_type::{DeclaredType, read_declared_type};
use crate::domain::types::database::{DbError, Quoting, quote_identifier};
use futures_util::TryStreamExt;
use futures_util::stream::BoxStream;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteRow};
use sqlx::{AssertSqlSafe, Connection, Row};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub struct SqliteSnapshot {
    connection: SqliteConnection,
    /// Whether SQLite keeps a writer from changing what is read. Otherwise the file
    /// has to be the same afterwards.
    pub is_locked: bool,
}

/// What the values of a column are, of the rows that are read and without the NULLs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Integers,
    /// Reals, and integers that a real holds exactly.
    Numbers,
    Texts,
    Blobs,
    /// SQLite types values and not columns, so there can be any of them in one.
    Mixed,
}

pub struct SnapshotColumn {
    /// One without a name is called after its place, as in a CSV.
    pub name: String,
    pub kind: ColumnKind,
}

impl SqliteSnapshot {
    /// Read-only, and in one transaction until it is closed, which the first read
    /// begins. It does not wait for a lock, and a set `stop` ends what the connection
    /// is running.
    pub async fn open(path: &Path, stop: Arc<AtomicBool>) -> Result<Self, DbError> {
        let is_locked = !is_closed_in_wal_mode(path);
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .busy_timeout(Duration::ZERO)
            // Rows SQLite reads ahead, each of which may be a large one. With one row the
            // copy of a table of small ones takes twice as long as with these.
            .row_buffer_size(4)
            .immutable(!is_locked);
        let mut connection = connect(options, stop).await?;
        sqlx::query("BEGIN")
            .execute(&mut connection)
            .await
            .map_err(driver_error)?;
        Ok(Self {
            connection,
            is_locked,
        })
    }

    pub async fn close(self) {
        // Every row was read.
        let _ = self.connection.close().await;
    }

    /// The tables and views, as `kurama db <FILE> --tables` lists them.
    pub async fn tables(&mut self) -> Result<Vec<String>, DbError> {
        sqlx::query_scalar(TABLE_NAMES)
            .fetch_all(&mut self.connection)
            .await
            .map_err(driver_error)
    }

    /// The columns of `table`, of the kinds that its rows hold: each of them, or the
    /// `first` ones.
    pub async fn columns(
        &mut self,
        table: &str,
        first: Option<usize>,
    ) -> Result<Vec<SnapshotColumn>, DbError> {
        let declared: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT name, type FROM pragma_table_xinfo(?1) WHERE hidden <> 1 ORDER BY cid",
        )
        .bind(table)
        .fetch_all(&mut self.connection)
        .await
        .map_err(driver_error)?;
        // Beyond 2^53 a real does not have every integer.
        let kinds = declared.iter().map(|(name, _)| {
            let column = quote_identifier(name, Quoting::Ansi);
            format!(
                "group_concat(DISTINCT CASE WHEN typeof({column}) = 'integer' \
                 AND {column} NOT BETWEEN -9007199254740992 AND 9007199254740992 \
                 THEN 'long' ELSE typeof({column}) END)"
            )
        });
        let kinds: Vec<_> = kinds.collect();
        let sql = format!(
            "SELECT {} FROM ({})",
            kinds.join(", "),
            rows_sql(table, first)
        );
        let row = sqlx::query(AssertSqlSafe(sql))
            .fetch_one(&mut self.connection)
            .await
            .map_err(driver_error)?;
        let column = |(index, (name, declared)): (usize, (String, Option<String>))| {
            let stored: Option<String> = row.try_get(index).map_err(driver_error)?;
            Ok(SnapshotColumn {
                name: if name.is_empty() {
                    format!("column{index}")
                } else {
                    name
                },
                kind: column_kind(&stored.unwrap_or_default(), &declared.unwrap_or_default()),
            })
        };
        declared.into_iter().enumerate().map(column).collect()
    }

    /// Every row of `table`, or the `first` ones, whose values `sqlite::stored_value`
    /// reads.
    pub fn rows(
        &mut self,
        table: &str,
        first: Option<usize>,
    ) -> BoxStream<'_, Result<SqliteRow, DbError>> {
        let sql = AssertSqlSafe(rows_sql(table, first));
        Box::pin(
            sqlx::query(sql)
                .fetch(&mut self.connection)
                .map_err(driver_error),
        )
    }
}

/// `*` has the columns that `columns` asks for, in that order.
fn rows_sql(table: &str, first: Option<usize>) -> String {
    let limit = first
        // A greater one is a real for SQLite, which it refuses.
        .map(|rows| format!(" LIMIT {}", rows.min(i64::MAX as usize)))
        .unwrap_or_default();
    format!(
        "SELECT * FROM {}{limit}",
        quote_identifier(table, Quoting::Ansi)
    )
}

/// The kind of a column with the storage classes `stored`. Without a value it is
/// what it was `declared` as, so that a statement does not fail for want of a row.
fn column_kind(stored: &str, declared: &str) -> ColumnKind {
    let stored: Vec<_> = stored
        .split(',')
        .filter(|kind| !["", "null"].contains(kind))
        .collect();
    let all = |known: &[&str]| stored.iter().all(|kind| known.contains(kind));
    if stored.is_empty() {
        match read_declared_type(Some(declared)) {
            DeclaredType::Number if declared.to_ascii_lowercase().contains("int") => {
                ColumnKind::Integers
            }
            DeclaredType::Number => ColumnKind::Numbers,
            _ => ColumnKind::Texts,
        }
    } else if all(&["integer", "long"]) {
        ColumnKind::Integers
    } else if all(&["integer", "real"]) {
        ColumnKind::Numbers
    } else if all(&["text"]) {
        ColumnKind::Texts
    } else if all(&["blob"]) {
        ColumnKind::Blobs
    } else {
        ColumnKind::Mixed
    }
}

/// Whether the file is in WAL mode and nobody has it open: no `-wal` holds a change.
/// SQLite makes a `-wal` and a `-shm` to read such a file, and leaves them there
/// where it cannot write. Told that the file does not change, it makes none.
fn is_closed_in_wal_mode(path: &Path) -> bool {
    let mut header = [0; 20];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut header));
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let has_changes = std::fs::metadata(wal).is_ok_and(|wal| wal.len() > 0);
    read.is_ok() && header[18..] == [2, 2] && !has_changes
}

#[cfg(test)]
#[path = "sqlite_snapshot_tests.rs"]
mod tests;
