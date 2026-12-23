//! The leading lines of a CSV file that DuckDB leaves out: where they do not
//! fit the columns it settles on, it starts to read below them and says so
//! only in `sniff_csv`.
use super::{connection::Connection, result, sql};
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataOperation, DataRequest, DataSource, InputFile,
};
use serde_json::Value;

/// Count the lines of `files` that are not read into `source.skipped_lines`.
///
/// DuckDB reads the files of a source as it does the first one, so the question
/// about that file answers for all. With `union_by_name` each file is on its
/// own, and more than one is not counted.
pub(super) fn count_skipped(
    connection: &Connection,
    request: &DataRequest,
    statement: Option<&Value>,
    source: &mut DataSource,
    files: &[&InputFile],
) -> Result<(), DataError> {
    // An empty file has no line to lose, and DuckDB refuses the question where
    // a header is given.
    let Some(first) = files.first().filter(|file| file.size > 0) else {
        return Ok(());
    };
    if source.format != Some(DataFormat::Csv)
        || (source.union_by_name && files.len() > 1)
        || !is_read(request, statement, &source.name)
    {
        return Ok(());
    }
    let question = sql::sniff_sql(source, first);
    let answer = result::collect_complete(connection, &question, &DataLimits::default())?;
    let skipped = answer.first().and_then(|row| result::number(row.first()));
    let skipped = skipped.ok_or(DataError::Engine("source schema"))?;
    if skipped == 0 {
        return Ok(());
    }
    // A line that is not in the format given is an error, wherever it is.
    if source.header.is_some() || source.delimiter.is_some() {
        let source_name = source.name.clone();
        return Err(DataError::LeadingLines { source_name });
    }
    source.files_read = files.iter().filter(|file| file.size > 0).count() as u64;
    source.skipped_lines = Some(skipped * source.files_read);
    Ok(())
}

/// Whether the request reads rows or columns of the source `name`.
fn is_read(request: &DataRequest, statement: Option<&Value>, name: &str) -> bool {
    match (request.operation(), statement) {
        (DataOperation::Tables | DataOperation::Explain, _) => false,
        (_, Some(statement)) => sql::reads_table(statement, name),
        (_, None) => {
            let table = request.args().table.as_deref();
            table.is_some_and(|table| table.eq_ignore_ascii_case(name))
        }
    }
}

#[cfg(test)]
#[path = "leading_lines_tests.rs"]
mod tests;
