//! Owned DuckDB C handles: single statements, true chunk streaming, checked fetch errors and interrupt.
use super::{cell::Rows, handles::*, refusal, sql};
use crate::domain::types::dataset::{DataError, InvalidInput, ScanContext, SqlFault, sql_string};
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
    cancelled: AtomicBool,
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
    connection: ffi::duckdb_connection,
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

    /// The bound statement, or the engine's error when it does not bind.
    fn prepare(&self, sql: &str) -> Result<Result<Statement, Value>, DataError> {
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
            return Ok(Err(unsafe {
                engine_error(ffi::duckdb_prepare_error(statement.0))
            }));
        }
        Ok(Ok(statement))
    }

    /// The parsed statement, for the caller that wants what it references.
    /// `sql` is what the person typed: a fault names its place there.
    pub fn validate_select(&self, sql: &str, tables: &[String]) -> Result<Value, DataError> {
        let tree = self.parse(sql)?;
        // Inspect DuckDB's parsed tree before binding user SQL. Only registered
        // views/CTEs and pure table generators are accepted; secret introspection,
        // query('...') and direct file readers are not analysis inputs.
        let names = tables.iter().map(|s| s.to_ascii_lowercase()).collect();
        if let Err(reference) = sql::check_tables(&tree, &names) {
            return Err(refusal::explain_reference(sql, reference, tables).into());
        }
        let statement = match self.prepare(sql)? {
            Ok(statement) => statement,
            Err(error) => {
                let columns = self.source_columns()?;
                return Err(refusal::explain_binding(sql, &tree, &error, &columns).into());
            }
        };
        if unsafe { ffi::duckdb_prepared_statement_type(statement.0) }
            != ffi::duckdb_statement_type_DUCKDB_STATEMENT_TYPE_SELECT
        {
            return Err(SqlFault::unexplained().into());
        }
        Ok(tree)
    }

    /// DuckDB's tree of one SELECT, read without binding it.
    fn parse(&self, sql: &str) -> Result<Value, DataError> {
        let tree = self.read_json(&format!("json_serialize_sql({})", sql_string(sql)))?;
        if tree["error"] != false {
            return Err(refusal::explain_parse(sql, &tree).into());
        }
        if tree["statements"].as_array().is_none_or(|s| s.len() != 1) {
            return Err(SqlFault::unexplained().into());
        }
        Ok(tree)
    }

    /// The columns of the views, from the catalog: no file is read again.
    fn source_columns(&self) -> Result<Vec<refusal::SourceColumn>, DataError> {
        let columns = self.read_json(
            "to_json((SELECT list([table_name, column_name] ORDER BY table_name, column_index) \
             FROM duckdb_columns() WHERE NOT internal))",
        )?;
        Ok(serde_json::from_value(columns).unwrap_or_default())
    }

    /// The one JSON text `expression` is.
    fn read_json(&self, expression: &str) -> Result<Value, DataError> {
        let mut result = ResultSet::new();
        if unsafe {
            ffi::duckdb_query(
                self.connection,
                cstring(&format!("SELECT {expression}"))?.as_ptr().cast(),
                &mut result.0,
            )
        } != ffi::DuckDBSuccess
        {
            return Err(result_error(&mut result, "statement check"));
        }
        unsafe {
            let text = ffi::duckdb_value_varchar(&mut result.0, 0, 0);
            if text.is_null() {
                return Ok(Value::Null);
            }
            let value = serde_json::from_slice(CStr::from_ptr(text).to_bytes());
            ffi::duckdb_free(text.cast());
            value.map_err(|_| DataError::Engine("statement check"))
        }
    }

    /// Visit a chunk at a time; false stops fetching. An empty final fetch is
    /// success only if the engine has no stored error (including late CSV errors).
    pub fn stream(
        &self,
        sql: &str,
        mut visit: impl FnMut(&Rows) -> Result<bool, DataError>,
    ) -> Result<Vec<Column>, DataError> {
        let statement = self.prepare(sql)?.map_err(|_| SqlFault::unexplained())?;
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
    refusal::parse_error(&unsafe { CStr::from_ptr(text) }.to_string_lossy())
}

fn result_error(result: &mut ResultSet, stage: &'static str) -> DataError {
    match unsafe { ffi::duckdb_result_error_type(&mut result.0) } {
        ffi::duckdb_error_type_DUCKDB_ERROR_PARSER | ffi::duckdb_error_type_DUCKDB_ERROR_BINDER => {
            SqlFault::unexplained().into()
        }
        ffi::duckdb_error_type_DUCKDB_ERROR_INTERRUPT => {
            DataError::Interrupted(ScanContext::default())
        }
        // A remote HTTP error could be a transport failure or a service rejection;
        // classify a known status without returning any driver text. The rest of
        // the structured error holds what the service answered.
        ffi::duckdb_error_type_DUCKDB_ERROR_HTTP => {
            // SAFETY: the result holds its error until it is destroyed.
            let error = unsafe { engine_error(ffi::duckdb_result_error(&mut result.0)) };
            let text = error["exception_message"].as_str().unwrap_or_default();
            if contains_http_status(text, "403") {
                DataError::S3Rejected("AccessDenied or expired credentials".into())
            } else if contains_http_status(text, "404") {
                DataError::S3Rejected("NoSuchKey".into())
            } else {
                DataError::S3Failed
            }
        }
        _ => DataError::Engine(stage),
    }
}

fn contains_http_status(text: &str, status: &str) -> bool {
    text.contains(&format!("HTTP {status}")) || text.contains(&format!("({status})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_engine_http_status_does_not_classify_object_names() {
        assert!(!contains_http_status(
            "connection failed for s3://bucket/2024/403/data.parquet",
            "403"
        ));
        assert!(contains_http_status("request failed with HTTP 403", "403"));
        assert!(contains_http_status("Forbidden (403)", "403"));
    }
}
