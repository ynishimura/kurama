//! Rows written into a table of the session, value by value. DuckDB turns each value
//! into the type of its column.
use super::connection::Connection;
use super::handles::{Appender, cstring, kurama_append_blob};
use crate::adapters::database::sqlite::StoredValue;
use crate::domain::types::TableName;
use crate::domain::types::dataset::DataError;
use libduckdb_sys as ffi;
use std::ptr;

impl Appender {
    /// To the end of `table`. The connection has to outlive the appender.
    pub(super) fn to(connection: &Connection, table: &TableName) -> Result<Self, DataError> {
        let schema = table.sqlite_file.as_deref().unwrap_or("main");
        let (schema, name) = (cstring(schema)?, cstring(&table.name)?);
        let mut appender = Self(ptr::null_mut());
        // SAFETY: the connection is live, and the names are until the call ends.
        check(unsafe {
            ffi::duckdb_appender_create(
                connection.connection,
                schema.as_ptr().cast(),
                name.as_ptr().cast(),
                &mut appender.0,
            )
        })?;
        Ok(appender)
    }

    /// The next value of the row.
    pub(super) fn append(&self, value: StoredValue) -> Result<(), DataError> {
        // SAFETY: the appender is live, and DuckDB copies what a pointer names.
        check(unsafe {
            match value {
                StoredValue::Null => ffi::duckdb_append_null(self.0),
                StoredValue::Integer(integer) => ffi::duckdb_append_int64(self.0, integer),
                StoredValue::Real(real) => ffi::duckdb_append_double(self.0, real),
                StoredValue::Text(text) => ffi::duckdb_append_varchar_length(
                    self.0,
                    text.as_ptr().cast(),
                    text.len() as u64,
                ),
                StoredValue::Blob(bytes) => {
                    kurama_append_blob(self.0, bytes.as_ptr().cast(), bytes.len() as u64)
                }
            }
        })
    }

    pub(super) fn end_row(&self) -> Result<(), DataError> {
        // SAFETY: the appender is live.
        check(unsafe { ffi::duckdb_appender_end_row(self.0) })
    }

    /// Write what it has into the table, whose blocks can go to disk.
    pub(super) fn flush(&self) -> Result<(), DataError> {
        // SAFETY: the appender is live.
        check(unsafe { ffi::duckdb_appender_flush(self.0) })
    }

    /// Write what is still in memory, which dropping it does without a word.
    pub(super) fn close(self) -> Result<(), DataError> {
        // SAFETY: the appender is live, and destroyed after this.
        check(unsafe { ffi::duckdb_appender_close(self.0) })
    }
}

fn check(state: ffi::duckdb_state) -> Result<(), DataError> {
    if state == ffi::DuckDBSuccess {
        Ok(())
    } else {
        Err(DataError::Engine("source copy"))
    }
}
