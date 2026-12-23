//! The leading lines of a CSV file that DuckDB leaves out: where they do not
//! fit the columns it settles on, it starts to read below them and says so
//! only in `sniff_csv`.
use super::{connection::Connection, result, sql};
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataOperation, DataRequest, DataSource, InputFile,
};
use serde_json::Value;

/// How many files of a source DuckDB opens to settle its columns, whatever the
/// request then reads.
const OPENED_FOR_COLUMNS: usize = 10;

/// Count the lines of `files` that are not read into `source.skipped_lines`.
///
/// DuckDB reads every file as it does the first one, so where the files do not
/// lose the same number of lines, one of them would lose too many or too few.
/// Those are read each in its own way, `union_by_name`, if their columns are
/// the same: one that a file lacks would be NULL without a word.
pub(super) fn count_skipped(
    connection: &Connection,
    request: &DataRequest,
    statement: Option<&Value>,
    source: &mut DataSource,
    files: &[&InputFile],
) -> Result<(), DataError> {
    let checked = files_to_check(request, statement, source).min(files.len());
    if checked == 0 {
        return Ok(());
    }
    let mut found = sniff(connection, source, &files[..checked])?;
    if !found.same_lines && checked < files.len() {
        found = sniff(connection, source, files)?;
    }
    if found.lines == 0 {
        return Ok(());
    }
    let source_name = source.name.clone();
    // A line that is not in the format given is an error, wherever it is.
    if source.header.is_some() || source.delimiter.is_some() {
        return Err(DataError::LeadingLines { source_name });
    }
    if !(found.same_lines || found.same_columns || source.union_by_name) {
        return Err(DataError::DifferentColumns { source_name });
    }
    source.union_by_name |= !found.same_lines;
    source.skipped_lines = Some(found.lines);
    Ok(())
}

/// How many files of `source` to ask about: those the request reads, but for a
/// description or a preview only the ones that are opened anyway.
fn files_to_check(request: &DataRequest, statement: Option<&Value>, source: &DataSource) -> usize {
    let read = match statement {
        Some(statement) => sql::reads_table(statement, &source.name),
        None => {
            let table = request.args().table.as_deref();
            table.is_some_and(|table| table.eq_ignore_ascii_case(&source.name))
        }
    };
    if !read || source.format != Some(DataFormat::Csv) {
        return 0;
    }
    match request.operation() {
        DataOperation::Tables | DataOperation::Explain => 0,
        DataOperation::Describe | DataOperation::Preview => OPENED_FOR_COLUMNS,
        DataOperation::Summary | DataOperation::Query | DataOperation::Export => usize::MAX,
    }
}

/// What DuckDB says about files of one source.
struct Sniffed {
    /// The leading lines that are not read, of all files.
    lines: u64,
    /// Every file loses the same number of them.
    same_lines: bool,
    /// Every file has the same columns, in any order.
    same_columns: bool,
}

fn sniff(
    connection: &Connection,
    source: &DataSource,
    files: &[&InputFile],
) -> Result<Sniffed, DataError> {
    let answer = result::collect_complete(
        connection,
        &sql::sniff_sql(source, files),
        &DataLimits::default(),
    )?;
    let number = |column| {
        answer
            .first()
            .and_then(|row| result::number(row.get(column)))
    };
    let (Some(lines), Some(line_counts), Some(column_sets)) = (number(0), number(1), number(2))
    else {
        return Err(DataError::Engine("source schema"));
    };
    Ok(Sniffed {
        lines,
        same_lines: line_counts == 1,
        same_columns: column_sets == 1,
    })
}

#[cfg(test)]
#[path = "leading_lines_tests.rs"]
mod tests;
