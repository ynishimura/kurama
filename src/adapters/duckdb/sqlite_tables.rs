//! The tables of SQLite files as tables of the session. DuckDB reads such a file only
//! with an extension, which is not loaded: the rows that a request reads are copied.
use super::connection::{Cancellation, Connection};
use super::handles::Appender;
use super::verify_local_inputs;
use crate::adapters::database::sqlite::stored_value;
use crate::adapters::database::sqlite_snapshot::{ColumnKind, SnapshotColumn, SqliteSnapshot};
use crate::domain::types::TableName;
use crate::domain::types::database::DbError;
use crate::domain::types::dataset::{DataError, DataFormat, DataSource, InputFile, sql_identifier};
use futures_util::TryStreamExt;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tokio::runtime::Handle;

/// How long another process may hold the lock of a file.
const LOCK_WAIT_SECS: u64 = 5;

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
    let sources = sources.iter_mut();
    for source in sources.filter(|source| source.format == Some(DataFormat::Sqlite)) {
        let file = files.iter().position(|file| file.source == source.name);
        let input = files.remove(file.expect("a resolved input"));
        let snapshot = Handle::current().block_on(async {
            let stop = cancel.cancelled.clone();
            let wait = Duration::from_secs(timeout_secs.min(LOCK_WAIT_SECS));
            let mut snapshot = SqliteSnapshot::open(Path::new(&input.uri), wait, stop).await?;
            source.tables = snapshot.tables().await?;
            Ok(snapshot)
        });
        let snapshot = snapshot.map_err(|error| not_read(&input, error))?;
        open.insert(source.name.clone(), SqliteFile { input, snapshot });
    }
    Ok(open)
}

impl SqliteFile {
    /// Create `tables` in the session, `with_rows` or with their columns alone, and
    /// note in `source` which of these hold values of several types.
    pub(super) fn copy(
        mut self,
        connection: &Connection,
        tables: &[TableName],
        source: &mut DataSource,
        with_rows: bool,
    ) -> Result<(), DataError> {
        let runtime = Handle::current();
        for table in tables {
            let columns = runtime
                .block_on(self.snapshot.columns(&table.name))
                .map_err(|error| not_read(&self.input, error))?;
            connection.execute(&table_sql(table, &columns), "source schema")?;
            if with_rows {
                runtime.block_on(self.copy_rows(connection, table, &columns))?;
            }
            let mixed = columns
                .iter()
                .filter(|column| column.kind == ColumnKind::Mixed);
            let mixed = mixed.map(|column| format!("{}.{}", table.name, column.name));
            source.mixed_columns.extend(mixed);
        }
        let is_locked = self.snapshot.is_locked;
        runtime.block_on(self.snapshot.close());
        if is_locked {
            return Ok(());
        }
        verify_local_inputs(&[self.input])
    }

    async fn copy_rows(
        &mut self,
        connection: &Connection,
        table: &TableName,
        columns: &[SnapshotColumn],
    ) -> Result<(), DataError> {
        let input = &self.input;
        let appender = Appender::to(connection, table)?;
        let mut rows = self.snapshot.rows(&table.name, columns);
        while let Some(row) = rows
            .try_next()
            .await
            .map_err(|error| not_read(input, error))?
        {
            for (index, column) in columns.iter().enumerate() {
                let value = stored_value(&row, index, &column.name)
                    .map_err(|error| not_read(input, error))?;
                appender.append(value)?;
            }
            appender.end_row()?;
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
        source: error,
    }
}

#[cfg(test)]
#[path = "sqlite_tables_tests.rs"]
mod tests;
