//! The tables of SQLite files as tables of the session. DuckDB reads such a file only
//! with an extension, which is not loaded: the rows that a request reads are copied.
use super::connection::{Cancellation, Connection};
use super::handles::Appender;
use super::verify_local_inputs;
use crate::adapters::database::sqlite::{StoredValue, stored_value};
use crate::adapters::database::sqlite_snapshot::{ColumnKind, SnapshotColumn, SqliteSnapshot};
use crate::domain::types::database::{DbError, DbFailure};
use crate::domain::types::dataset::{
    DataError, DataFormat, DataOperation, DataSource, InputFile, sql_identifier,
};
use crate::domain::types::{PlainName, TableName};
use futures_util::TryStreamExt;
use std::collections::BTreeMap;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

/// How long other processes may hold the locks of the files.
const LOCK_WAIT: Duration = Duration::from_secs(1);

/// How much the engine keeps of the copied values before it writes them into the
/// table: it would count 204,800 rows, of any size.
const UNWRITTEN_BYTES: usize = 4 * 1024 * 1024;

/// One SQLite file, open. Its methods wait for it, on the blocking thread that the
/// session has.
pub(super) struct SqliteFile {
    input: InputFile,
    snapshot: SqliteSnapshot,
}

/// Open the SQLite files of `sources`, each by the name of its source, and note in
/// that one which tables there are. DuckDB opens none of them, so they leave the
/// `files` that it may read.
pub(super) fn open_all(
    sources: &mut [DataSource],
    files: &mut Vec<InputFile>,
    timeout_secs: u64,
    cancel: &Cancellation,
) -> Result<BTreeMap<String, SqliteFile>, DataError> {
    let mut open = BTreeMap::new();
    // Before the timeout, whose error does not say that a file is locked.
    let wait_ends = Instant::now() + LOCK_WAIT.min(Duration::from_secs(timeout_secs) / 2);
    let sources = sources.iter_mut();
    for source in sources.filter(|source| source.format == Some(DataFormat::Sqlite)) {
        let file = files.iter().position(|file| file.source == source.name);
        let input = files.remove(file.expect("a resolved input"));
        let snapshot = loop {
            cancel.check()?;
            let opened = Handle::current().block_on(async {
                let stop = cancel.cancelled.clone();
                let mut snapshot = SqliteSnapshot::open(Path::new(&input.uri), stop).await?;
                source.tables = snapshot.tables().await?;
                Ok(snapshot)
            });
            match opened {
                Err(DbError::Failed(DbFailure::Locked)) if Instant::now() < wait_ends => {
                    sleep(Duration::from_millis(20));
                }
                opened => break opened.map_err(|error| not_read(&input, error))?,
            }
        };
        open.insert(source.name.clone(), SqliteFile { input, snapshot });
    }
    Ok(open)
}

impl SqliteFile {
    /// Create `tables` in the session with the rows that `operation` needs, and note in
    /// `source` which columns hold values of several types. Their names are the answer.
    pub(super) fn copy(
        mut self,
        connection: &Connection,
        tables: &[TableName],
        source: &mut DataSource,
        operation: DataOperation,
        max_rows: usize,
    ) -> Result<Vec<Option<PlainName>>, DataError> {
        let runtime = Handle::current();
        // One more says that there are more.
        let first = (operation == DataOperation::Preview).then(|| max_rows.saturating_add(1));
        let mut mixed = vec![];
        for table in tables {
            let columns = runtime
                .block_on(self.snapshot.columns(&table.name, first))
                .map_err(|error| not_read(&self.input, error))?;
            connection.execute(&table_sql(table, &columns), "source schema")?;
            if operation != DataOperation::Describe {
                runtime.block_on(self.copy_rows(connection, table, &columns, first))?;
            }
            for SnapshotColumn { name, kind } in &columns {
                if *kind == ColumnKind::Mixed {
                    let column = format!("{}.{name}", table.name);
                    source.mixed_columns.push(column);
                    mixed.push(PlainName::of(&[table.parts(), vec![name]].concat()));
                }
            }
        }
        let is_locked = self.snapshot.is_locked;
        runtime.block_on(self.snapshot.close());
        if !is_locked {
            verify_local_inputs(&[self.input])?;
        }
        Ok(mixed)
    }

    async fn copy_rows(
        &mut self,
        connection: &Connection,
        table: &TableName,
        columns: &[SnapshotColumn],
        first: Option<usize>,
    ) -> Result<(), DataError> {
        let input = &self.input;
        let appender = Appender::to(connection, table)?;
        let mut unwritten = 0;
        let mut rows = self.snapshot.rows(&table.name, first);
        while let Some(row) = rows
            .try_next()
            .await
            .map_err(|error| not_read(input, error))?
        {
            for (index, column) in columns.iter().enumerate() {
                let value = stored_value(&row, index, &column.name)
                    .map_err(|error| not_read(input, error))?;
                unwritten += match value {
                    StoredValue::Text(text) => text.len(),
                    StoredValue::Blob(bytes) => bytes.len(),
                    StoredValue::Null | StoredValue::Integer(_) | StoredValue::Real(_) => 8,
                };
                appender.append(value)?;
            }
            appender.end_row()?;
            if unwritten >= UNWRITTEN_BYTES {
                appender.flush()?;
                unwritten = 0;
            }
        }
        appender.close()
    }
}

/// The table, in a schema with the name of its file.
fn table_sql(table: &TableName, columns: &[SnapshotColumn]) -> String {
    let columns = columns.iter().map(|column| {
        let kind = match column.kind {
            ColumnKind::Integers => "BIGINT",
            ColumnKind::Numbers => "DOUBLE",
            ColumnKind::Blobs => "BLOB",
            // Text is what holds each of the types, and none of them wrong.
            ColumnKind::Texts | ColumnKind::Mixed => "VARCHAR",
        };
        format!("{} {kind}", sql_identifier(&column.name))
    });
    let columns: Vec<_> = columns.collect();
    let schema = table
        .sqlite_file
        .as_deref()
        .expect("a table of a SQLite file");
    format!(
        "CREATE SCHEMA IF NOT EXISTS {}; CREATE TABLE {}({})",
        sql_identifier(schema),
        table.sql(),
        columns.join(", ")
    )
}

fn not_read(input: &InputFile, error: DbError) -> DataError {
    DataError::Sqlite {
        source_name: input.source.clone(),
        path: input.uri.clone(),
        source: error,
    }
}

#[cfg(test)]
#[path = "sqlite_tables_tests.rs"]
mod tests;
