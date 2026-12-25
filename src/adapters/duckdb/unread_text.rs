//! What DuckDB leaves out of a CSV file and says only in `sniff_csv`: leading
//! lines that do not fit the columns it settles on, and what it takes for a
//! comment.
use super::{connection::Connection, result, sql};
use crate::domain::types::CellValue;
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataOperation, DataRequest, DataSource, InputFile,
};
use serde_json::Value;

/// Note in `source` what is not read of the first of `files`. DuckDB reads the
/// others as it does that one or each in its own way, and a question for every
/// file would take longer than the read.
pub(super) fn note_unread(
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
    if source.format != Some(DataFormat::Csv) || !is_read(request, statement, source) {
        return Ok(());
    }
    let question = sql::sniff_sql(source, first);
    let answer = result::collect_complete(connection, &question, &DataLimits::default())?;
    let answer = answer.first().ok_or(DataError::Engine("source schema"))?;
    let skipped = result::number(answer.first()).ok_or(DataError::Engine("source schema"))?;
    // A line that is not in the format given is an error, wherever it is.
    if skipped > 0 && (source.header.is_some() || source.delimiter.is_some()) {
        let source_name = source.name.clone();
        return Err(DataError::LeadingLines { source_name });
    }
    source.skipped_lines = (skipped > 0).then_some(skipped);
    if source.comment.is_none() {
        let guess = answer.get(1).and_then(CellValue::as_str);
        source.guessed_comment = guess.filter(|text| *text != "(empty)").map(Into::into);
    }
    source.file_count = files.len();
    Ok(())
}

/// Whether the request reads rows or columns of `source`.
fn is_read(request: &DataRequest, statement: Option<&Value>, source: &DataSource) -> bool {
    match (request.operation(), statement) {
        (DataOperation::Tables | DataOperation::Explain, _) => false,
        (_, Some(statement)) => source.names().any(|name| sql::reads_table(statement, name)),
        (_, None) => {
            let table = request.args().table.as_deref();
            table.is_some_and(|table| table.eq_ignore_ascii_case(&source.name))
        }
    }
}

#[cfg(test)]
#[path = "unread_text_tests.rs"]
mod tests;
