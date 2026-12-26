//! Owned DuckDB result handles, the columns a result declares, and a noexcept bridge to the calls that allocate.
use super::engine_type::EngineType;
use crate::domain::types::dataset::{DataError, InvalidInput};
use libduckdb_sys as ffi;
use std::ffi::{CStr, c_char, c_void};
use zeroize::Zeroizing;

unsafe extern "C" {
    fn kurama_column_type(result: *mut ffi::duckdb_result, index: u64) -> ffi::duckdb_logical_type;
    fn kurama_child_type(ty: ffi::duckdb_logical_type, index: u64) -> ffi::duckdb_logical_type;
    fn kurama_child_name(ty: ffi::duckdb_logical_type, index: u64) -> *mut c_char;
    pub(super) fn kurama_append_blob(
        appender: ffi::duckdb_appender,
        data: *const c_void,
        length: u64,
    ) -> ffi::duckdb_state;
}

macro_rules! owned_handle {
    ($name:ident, $raw:ty, $destroy:path) => {
        pub(super) struct $name(pub(super) $raw);
        impl Drop for $name {
            fn drop(&mut self) {
                // SAFETY: this is the sole owner, including null handles on failures.
                unsafe { $destroy(&mut self.0) };
            }
        }
    };
}
owned_handle!(Config, ffi::duckdb_config, ffi::duckdb_destroy_config);
owned_handle!(
    Statement,
    ffi::duckdb_prepared_statement,
    ffi::duckdb_destroy_prepare
);
owned_handle!(
    Extracted,
    ffi::duckdb_extracted_statements,
    ffi::duckdb_destroy_extracted
);
owned_handle!(ResultSet, ffi::duckdb_result, ffi::duckdb_destroy_result);
owned_handle!(
    Chunk,
    ffi::duckdb_data_chunk,
    ffi::duckdb_destroy_data_chunk
);
owned_handle!(Appender, ffi::duckdb_appender, ffi::duckdb_appender_destroy);
owned_handle!(
    LogicalType,
    ffi::duckdb_logical_type,
    ffi::duckdb_destroy_logical_type
);

impl ResultSet {
    pub(super) fn new() -> Self {
        // SAFETY: DuckDB accepts a zeroed result as an out parameter and in destroy.
        Self(unsafe { std::mem::zeroed() })
    }
}

/// The extra NUL-terminated allocation must be erased too: statements can
/// contain temporary credentials. DuckDB's own internal copies are engine-owned.
pub(super) fn cstring(value: &str) -> Result<Zeroizing<Vec<u8>>, DataError> {
    if value.as_bytes().contains(&0) {
        return Err(InvalidInput::NulByte.into());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(value.len() + 1));
    bytes.extend_from_slice(value.as_bytes());
    bytes.push(0);
    Ok(bytes)
}

/// The type below a list, an array, a struct, a map or a union, owned by the
/// caller; null when there is none.
///
/// # Safety
/// `ty` is a live logical type.
pub(super) unsafe fn child_type(
    ty: ffi::duckdb_logical_type,
    index: u64,
) -> ffi::duckdb_logical_type {
    unsafe { kurama_child_type(ty, index) }
}

/// The name of a struct field, a union member or an enum value.
///
/// # Safety
/// `ty` is a live logical type.
pub(super) unsafe fn child_name(
    ty: ffi::duckdb_logical_type,
    index: u64,
) -> Result<String, DataError> {
    unsafe {
        let name = kurama_child_name(ty, index);
        if name.is_null() {
            return Err(DataError::Engine("result schema"));
        }
        let text = CStr::from_ptr(name).to_string_lossy().into_owned();
        ffi::duckdb_free(name.cast());
        Ok(text)
    }
}

/// A column of a result: its name and what its vector holds.
pub struct Column {
    pub name: String,
    pub(super) ty: EngineType,
}

pub(super) fn result_columns(result: &mut ResultSet) -> Result<Vec<Column>, DataError> {
    // SAFETY: the result is live, and each logical type is owned until it has
    // been read. The calls that allocate go through the bridge, whose catch
    // also covers allocations before DuckDB's internal try blocks.
    unsafe {
        (0..ffi::duckdb_column_count(&mut result.0))
            .map(|index| {
                let ty = LogicalType(kurama_column_type(&mut result.0, index));
                let name = ffi::duckdb_column_name(&mut result.0, index);
                if ty.0.is_null() || name.is_null() {
                    return Err(DataError::Engine("result schema"));
                }
                Ok(Column {
                    name: CStr::from_ptr(name).to_string_lossy().into_owned(),
                    ty: EngineType::read(ty.0)?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    /// A missing handle is an answer the caller checks, not a crash inside
    /// the engine.
    #[test]
    fn data_engine_type_bridge_returns_null_for_missing_handles() {
        unsafe {
            assert!(kurama_column_type(ptr::null_mut(), 0).is_null());
            assert!(kurama_child_type(ptr::null_mut(), 0).is_null());
            assert!(kurama_child_name(ptr::null_mut(), 0).is_null());
            assert!(matches!(
                child_name(ptr::null_mut(), 0),
                Err(DataError::Engine("result schema"))
            ));
        }
    }
}
