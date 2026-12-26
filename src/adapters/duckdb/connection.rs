//! Owned DuckDB C handles: single statements, true chunk streaming, checked fetch errors and interrupt.
use super::{cell::Rows, handles::*, refusal, sql};
use crate::domain::types::dataset::{DataError, InvalidInput, ScanContext, SqlFault, sql_string};
use crate::domain::types::{PlainName, TableName};
use libduckdb_sys as ffi;
use serde_json::Value;
use std::{
    ffi::{CStr, c_char},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct InterruptPointer(ffi::duckdb_connection);
// DuckDB explicitly permits interrupt from another thread. The mutex ensures
// the owning worker cannot disconnect while the pointer is being used.
unsafe impl Send for InterruptPointer {}

#[derive(Default)]
pub struct Cancellation {
    connection: Mutex<Option<InterruptPointer>>,
    /// SQLite reads it while one of its files is copied.
    pub(super) cancelled: Arc<AtomicBool>,
}
impl Cancellation {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(pointer) = self.connection.lock().unwrap().as_ref() {
            // SAFETY: a live connection is registered until its owner drops.
            unsafe { ffi::duckdb_interrupt(pointer.0) };
        }
    }
    pub fn check(&self) -> Result<(), DataError> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(DataError::Interrupted(ScanContext::default()))
        } else {
            Ok(())
        }
    }
}

pub struct Connection {
    database: ffi::duckdb_database,
    pub(super) connection: ffi::duckdb_connection,
    cancel: Arc<Cancellation>,
}
impl Drop for Connection {
    fn drop(&mut self) {
        let mut pointer = self.cancel.connection.lock().unwrap();
        *pointer = None;
        // SAFETY: handles belong to this object; every result is already dropped.
        unsafe {
            ffi::duckdb_disconnect(&mut self.connection);
            ffi::duckdb_close(&mut self.database);
        }
    }
}

impl Connection {
    pub fn open(settings: &[(&str, String)], cancel: Arc<Cancellation>) -> Result<Self, DataError> {
        cancel.check()?;
        let mut config = Config(ptr::null_mut());
        // SAFETY: C out-pointers are initialized and all owned handles have Drop.
        unsafe {
            if ffi::duckdb_create_config(&mut config.0) != ffi::DuckDBSuccess {
                return Err(DataError::Engine("configuration"));
            }
            // `refusal` reads why a statement was refused out of these.
            let structured_errors = [("errors_as_json", String::from("true"))];
            for (key, value) in settings.iter().chain(&structured_errors) {
                if ffi::duckdb_set_config(
                    config.0,
                    cstring(key)?.as_ptr().cast(),
                    cstring(value)?.as_ptr().cast(),
                ) != ffi::DuckDBSuccess
                {
                    return Err(InvalidInput::EngineSetting {
                        name: (*key).into(),
                    }
                    .into());
                }
            }
            let mut db = Self {
                database: ptr::null_mut(),
                connection: ptr::null_mut(),
                cancel,
            };
            let mut error = ptr::null_mut();
            let status = ffi::duckdb_open_ext(ptr::null(), &mut db.database, config.0, &mut error);
            ffi::duckdb_free(error.cast());
            if status != ffi::DuckDBSuccess {
                return Err(DataError::Engine("engine startup"));
            }
            if ffi::duckdb_connect(db.database, &mut db.connection) != ffi::DuckDBSuccess {
                return Err(DataError::Engine("connection"));
            }
            *db.cancel.connection.lock().unwrap() = Some(InterruptPointer(db.connection));
            db.cancel.check()?;
            Ok(db)
        }
    }

    pub fn version() -> String {
        // SAFETY: library_version returns a static, NUL-terminated string.
        unsafe {
            CStr::from_ptr(ffi::duckdb_library_version())
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn execute(&self, sql: &str, stage: &'static str) -> Result<(), DataError> {
        self.cancel.check()?;
        let mut result = ResultSet::new();
        let status = unsafe {
            ffi::duckdb_query(
                self.connection,
                cstring(sql)?.as_ptr().cast(),
                &mut result.0,
            )
        };
        if status != ffi::DuckDBSuccess {
            return Err(result_error(&mut result, stage));
        }
        Ok(())
    }

    /// The bound statement. `explain` names the fault in one that does not bind.
    fn prepare(
        &self,
        sql: &str,
        explain: impl FnOnce(&Value) -> SqlFault,
    ) -> Result<Statement, DataError> {
        self.cancel.check()?;
        let mut extracted = Extracted(ptr::null_mut());
        // Unlike duckdb-rs prepare, do not execute preceding statements.
        let count = unsafe {
            ffi::duckdb_extract_statements(
                self.connection,
                cstring(sql)?.as_ptr().cast(),
                &mut extracted.0,
            )
        };
        if count != 1 {
            return Err(SqlFault::unexplained().into());
        }
        let mut statement = Statement(ptr::null_mut());
        let status = unsafe {
            ffi::duckdb_prepare_extracted_statement(
                self.connection,
                extracted.0,
                0,
                &mut statement.0,
            )
        };
        if status != ffi::DuckDBSuccess {
            // SAFETY: the text is the statement's until it is destroyed, and
            // null without a statement, which is what an exception leaves.
            let error = unsafe { engine_error(ffi::duckdb_prepare_error(statement.0)) };
            // Binding reads the head of each source again.
            return Err(match error["exception_type"].as_str() {
                Some("HTTP") => s3_error(&error),
                Some("IO" | "Out of Memory") => DataError::Engine("source schema"),
                _ => explain(&error).into(),
            });
        }
        Ok(statement)
    }

    /// The parsed statement, which reads no other than `tables`. `sql` is what
    /// the person typed: a fault names its place there. No source is opened.
    pub fn parse_select(&self, sql: &str, tables: &[TableName]) -> Result<Value, DataError> {
        // Inspect DuckDB's parsed tree before binding user SQL. Only registered
        // views/CTEs and pure table generators are accepted; secret introspection,
        // query('...') and direct file readers are not analysis inputs.
        let query = format!("SELECT json_serialize_sql({})", sql_string(sql));
        let mut result = ResultSet::new();
        if unsafe {
            ffi::duckdb_query(
                self.connection,
                cstring(&query)?.as_ptr().cast(),
                &mut result.0,
            )
        } != ffi::DuckDBSuccess
        {
            return Err(SqlFault::unexplained().into());
        }
        let tree = unsafe {
            let text = ffi::duckdb_value_varchar(&mut result.0, 0, 0);
            if text.is_null() {
                return Err(SqlFault::unexplained().into());
            }
            let tree = serde_json::from_slice::<Value>(CStr::from_ptr(text).to_bytes());
            ffi::duckdb_free(text.cast());
            tree.map_err(|_| SqlFault::unexplained())?
        };
        if tree["error"] != false {
            return Err(refusal::explain_parse(sql, &tree, tables).into());
        }
        if tree["statements"].as_array().is_none_or(|s| s.len() != 1) {
            return Err(SqlFault::unexplained().into());
        }
        if let Err(reference) = sql::check_tables(&tree, tables) {
            return Err(refusal::explain_reference(sql, reference, tables).into());
        }
        Ok(tree)
    }

    /// Bind the statement `tree` was parsed from to the views of the sources, whose
    /// columns `mixed` hold values of several types.
    pub fn bind_select(
        &self,
        sql: &str,
        tree: &Value,
        tables: &[TableName],
        mixed: &[Option<PlainName>],
    ) -> Result<(), DataError> {
        let explain =
            |error: &Value| refusal::explain_binding(self, sql, tree, tables, mixed, error);
        let statement = self.prepare(sql, explain)?;
        if unsafe { ffi::duckdb_prepared_statement_type(statement.0) }
            != ffi::duckdb_statement_type_DUCKDB_STATEMENT_TYPE_SELECT
        {
            return Err(SqlFault::unexplained().into());
        }
        Ok(())
    }

    /// Visit a chunk at a time; false stops fetching. An empty final fetch is
    /// success only if the engine has no stored error (including late CSV errors).
    pub fn stream(
        &self,
        sql: &str,
        mut visit: impl FnMut(&Rows) -> Result<bool, DataError>,
    ) -> Result<Vec<Column>, DataError> {
        let statement = self.prepare(sql, |_| SqlFault::unexplained())?;
        let mut result = ResultSet::new();
        if unsafe { ffi::duckdb_execute_prepared_streaming(statement.0, &mut result.0) }
            != ffi::DuckDBSuccess
        {
            return Err(result_error(&mut result, "query execution"));
        }
        let columns = result_columns(&mut result)?;
        loop {
            self.cancel.check()?;
            let chunk = Chunk(unsafe { ffi::duckdb_fetch_chunk(result.0) });
            if chunk.0.is_null() {
                if !unsafe { ffi::duckdb_result_error(&mut result.0) }.is_null() {
                    return Err(result_error(&mut result, "result fetch"));
                }
                break;
            }
            let rows = Rows {
                chunk: &chunk,
                columns: &columns,
            };
            if !visit(&rows)? {
                break;
            }
        }
        Ok(columns)
    }
}

/// The structured error behind one of the engine's error texts.
///
/// # Safety
/// `text` is null or a live string of the engine.
unsafe fn engine_error(text: *const c_char) -> Value {
    if text.is_null() {
        return Value::Null;
    }
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    // `Binder Error: {...}`, or the object alone.
    text.find('{')
        .and_then(|start| serde_json::from_str(&text[start..]).ok())
        .unwrap_or_default()
}

fn result_error(result: &mut ResultSet, stage: &'static str) -> DataError {
    match unsafe { ffi::duckdb_result_error_type(&mut result.0) } {
        ffi::duckdb_error_type_DUCKDB_ERROR_PARSER | ffi::duckdb_error_type_DUCKDB_ERROR_BINDER => {
            SqlFault::unexplained().into()
        }
        ffi::duckdb_error_type_DUCKDB_ERROR_INTERRUPT => {
            DataError::Interrupted(ScanContext::default())
        }
        ffi::duckdb_error_type_DUCKDB_ERROR_HTTP => {
            // SAFETY: the result holds its error until it is destroyed.
            s3_error(&unsafe { engine_error(ffi::duckdb_result_error(&mut result.0)) })
        }
        ffi::duckdb_error_type_DUCKDB_ERROR_CATALOG
        | ffi::duckdb_error_type_DUCKDB_ERROR_CONVERSION
        | ffi::duckdb_error_type_DUCKDB_ERROR_INVALID_INPUT => {
            // SAFETY: as above.
            let error = unsafe { engine_error(ffi::duckdb_result_error(&mut result.0)) };
            // The engine has no type of its own for a file that is at fault.
            let message = error["exception_message"].as_str().unwrap_or_default();
            match message.starts_with("CSV Error") || message.starts_with("Malformed JSON") {
                true => DataError::BrokenRow,
                false => DataError::Refused(stage),
            }
        }
        _ => DataError::Engine(stage),
    }
}

/// A remote HTTP error could be a transport failure or a service rejection;
/// classify a known status without returning any driver text.
fn s3_error(error: &Value) -> DataError {
    match error["status_code"].as_str() {
        Some("403") => DataError::S3Rejected("AccessDenied or expired credentials".into()),
        Some("404") => DataError::S3Rejected("NoSuchKey".into()),
        _ => DataError::S3Failed,
    }
}
