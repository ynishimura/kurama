//! Stream result cells into bounded JSON buffers, preserving nested structure and numeric precision.
use super::{cell::Rows, connection::Connection};
use crate::domain::types::CellValue;
use crate::domain::types::dataset::{DataColumn, DataError, DataLimits, DataResult};
use serde::Serialize;
use std::io::{self, Write};

/// Rows of a query kurama wrote itself, refused when the display limits cut
/// them short.
///
/// An internal query answers a question with one right answer -- how many row
/// groups, how many bytes moved -- and a limit meant for what a person sees on
/// screen must not silently shorten it. The caller gets the truncation as an
/// error it cannot ignore instead of rows it cannot tell apart from complete
/// ones.
pub fn collect_complete(
    connection: &Connection,
    sql: &str,
    limits: &DataLimits,
) -> Result<Vec<Vec<CellValue>>, DataError> {
    let result = collect(connection, sql, limits)?;
    if result.truncated {
        return Err(DataError::Incomplete);
    }
    Ok(result.rows)
}

/// `None` is "no number here", which is never the same answer as zero.
pub fn number(value: Option<&CellValue>) -> Option<u64> {
    value.and_then(|value| value.as_str()?.parse().ok())
}

pub fn collect(
    connection: &Connection,
    sql: &str,
    limits: &DataLimits,
) -> Result<DataResult, DataError> {
    let mut result = DataResult {
        columns: vec![],
        rows: vec![],
        row_count: 0,
        truncated: false,
        stop_reason: None,
        result_bytes: 2,
    };
    let columns = connection.stream(sql, |rows| {
        for row in 0..rows.len() {
            if result.rows.len() == limits.max_rows {
                result.stop_reason = Some("max_rows".into());
                return Ok(false);
            }
            let separator = usize::from(!result.rows.is_empty());
            let remaining = limits
                .max_result_bytes
                .saturating_sub(result.result_bytes + separator);
            let Some((values, bytes)) = row_values(rows, row, remaining)? else {
                result.stop_reason = Some("max_result_bytes".into());
                return Ok(false);
            };
            result.result_bytes += bytes + separator;
            result.rows.push(values);
        }
        Ok(true)
    })?;
    result.columns = columns
        .into_iter()
        .map(|column| DataColumn {
            data_type: column.ty.to_string(),
            name: column.name,
        })
        .collect();
    result.row_count = result.rows.len();
    result.truncated = result.stop_reason.is_some();
    Ok(result)
}

/// No cell is first copied into an unbounded String or Value. The row
/// and each nested JSON string stop writing as soon as their remaining budget
/// is exhausted. Only a completed bounded row becomes owned values.
fn row_values(
    rows: &Rows,
    row: usize,
    budget: usize,
) -> Result<Option<(Vec<CellValue>, usize)>, DataError> {
    let mut output = BoundedBytes::new(budget);
    if output.write_all(b"[").is_err() {
        return Ok(None);
    }
    for (index, cell) in rows.cells(row).enumerate() {
        if index > 0 && output.write_all(b",").is_err() {
            return Ok(None);
        }
        if cell.is_nested() && !cell.is_null() {
            let mut inner = BoundedBytes::new(output.remaining());
            if !write_json(&mut inner, &cell)? {
                return Ok(None);
            }
            let text = std::str::from_utf8(&inner.bytes).expect("JSON serialization is UTF-8");
            if !write_json(&mut output, text)? {
                return Ok(None);
            }
        } else if let Some(digits) = cell.number() {
            if !write_json(&mut output, &CellValue::number(digits))? {
                return Ok(None);
            }
        } else if !write_json(&mut output, &cell)? {
            return Ok(None);
        }
    }
    if output.write_all(b"]").is_err() {
        return Ok(None);
    }
    let bytes = output.bytes.len();
    let values =
        serde_json::from_slice(&output.bytes).map_err(|_| DataError::Engine("cell conversion"))?;
    Ok(Some((values, bytes)))
}

fn write_json(
    output: &mut BoundedBytes,
    value: &(impl Serialize + ?Sized),
) -> Result<bool, DataError> {
    match serde_json::to_writer(&mut *output, value) {
        Ok(()) => Ok(true),
        Err(_) if output.exceeded => Ok(false),
        Err(_) => Err(DataError::Engine("cell conversion")),
    }
}

struct BoundedBytes {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}
impl BoundedBytes {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            exceeded: false,
        }
    }
    fn remaining(&self) -> usize {
        self.limit - self.bytes.len()
    }
}
impl Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining() {
            self.exceeded = true;
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let required = self.bytes.len() + bytes.len();
        if required > self.bytes.capacity() {
            let capacity = required
                .max(self.bytes.capacity().saturating_mul(2))
                .min(self.limit);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
        sync::Arc,
    };

    // Measure only the calling test thread and only while a row is written.
    // This detects a full-cell clone before the bounded writer as well as a
    // writer that starts growing past the limit.
    thread_local! {
        static MEASURE: Cell<bool> = const { Cell::new(false) };
        static LARGEST: Cell<usize> = const { Cell::new(0) };
    }
    struct MeasuredAllocator;
    #[global_allocator]
    static ALLOCATOR: MeasuredAllocator = MeasuredAllocator;
    fn record_allocation(size: usize) {
        let _ = MEASURE.try_with(|measure| {
            if measure.get() {
                let _ = LARGEST.try_with(|largest| largest.set(largest.get().max(size)));
            }
        });
    }
    unsafe impl GlobalAlloc for MeasuredAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record_allocation(layout.size());
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            record_allocation(layout.size());
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }
        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            record_allocation(size);
            unsafe { System.realloc(pointer, layout, size) }
        }
    }

    /// The first row of `sql`, with `budget` bytes to write it in.
    fn first_row(sql: &str, budget: usize) -> Result<Option<(Vec<CellValue>, usize)>, DataError> {
        let connection = Connection::open(&[("threads", "1".into())], Arc::default()).unwrap();
        let mut row = None;
        connection.stream(sql, |rows| {
            // A stream may hand out a chunk with no rows before one with some.
            if rows.len() == 0 {
                return Ok(true);
            }
            row = Some(row_values(rows, 0, budget));
            Ok(false)
        })?;
        row.expect("the query answers a row")
    }

    #[test]
    fn data_result_budget_counts_json_escaping_and_row_brackets() {
        let sql = "SELECT '\"' || chr(10) || '日本語' AS text";
        let expected = serde_json::to_vec(&vec!["\"\n日本語"]).unwrap();
        assert!(first_row(sql, expected.len() - 1).unwrap().is_none());
        let (values, bytes) = first_row(sql, expected.len()).unwrap().unwrap();
        assert_eq!(serde_json::to_vec(&values).unwrap(), expected);
        assert_eq!(bytes, expected.len());
    }

    /// An untyped `NULL` is the engine's NULL type, whose vector need not
    /// say that its rows are missing.
    #[test]
    fn data_result_a_null_typed_column_is_null_also_inside_a_list() {
        let (values, _) = first_row("SELECT NULL AS missing, [NULL, NULL] AS nulls", 100)
            .unwrap()
            .unwrap();
        assert_eq!(values, vec![CellValue::Null, "[null,null]".into()]);
    }

    #[test]
    fn data_result_byte_writer_never_allocates_past_its_budget() {
        let large = "a".repeat(1_000_000);
        let mut writer = BoundedBytes::new(100);
        assert!(!write_json(&mut writer, &large).unwrap());
        assert!(writer.bytes.capacity() <= 100);
        assert!(writer.bytes.len() <= 100);
        let connection = Connection::open(&[("threads", "1".into())], Arc::default()).unwrap();
        let mut measured = None;
        connection
            .stream("SELECT repeat('a', 1000000) AS large", |rows| {
                if rows.len() == 0 {
                    return Ok(true);
                }
                LARGEST.set(0);
                MEASURE.set(true);
                let result = row_values(rows, 0, 100);
                MEASURE.set(false);
                measured = Some((result, LARGEST.get()));
                Ok(false)
            })
            .unwrap();
        let (result, largest) = measured.expect("the query answers a row");
        assert!(result.unwrap().is_none());
        assert!(
            largest <= 1_024,
            "a cell bypassed the 100-byte output budget with a {largest}-byte allocation"
        );
    }
}
