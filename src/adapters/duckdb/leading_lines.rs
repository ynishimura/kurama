//! The leading lines of a CSV file that DuckDB leaves out: where they do not
//! fit the columns it settles on, it starts to read below them and says so
//! only in `sniff_csv`.
use super::{connection::Connection, result, sql};
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataOperation, DataRequest, DataSource, InputFile,
    sql_string,
};
use serde_json::Value;

/// How many files of a source DuckDB opens to settle its columns, whatever the
/// request then reads.
const OPENED_FOR_COLUMNS: usize = 10;

/// Count the lines of `files` that are not read into `source.skipped_lines`,
/// and put the files in the order that loses no others: one that fits is read
/// without as many lines as the first file loses.
pub(super) fn count_skipped(
    connection: &Connection,
    request: &DataRequest,
    statement: Option<&Value>,
    source: &mut DataSource,
    files: &mut [&InputFile],
) -> Result<(), DataError> {
    let checked = files_to_check(request, statement, source).min(files.len());
    if checked == 0 {
        return Ok(());
    }
    let files = &mut files[..checked];
    let given = files.to_vec();
    let mut skipped = 0;
    for (place, (lines, file)) in skipped_per_file(connection, &given)?
        .into_iter()
        .enumerate()
    {
        files[place] = given[file as usize];
        skipped += lines;
    }
    if skipped == 0 {
        return Ok(());
    }
    // A row that is not in the format given is an error, wherever it is.
    if source.header.is_some() {
        return Err(DataError::Engine(
            "a read of the leading lines, which do not fit the columns",
        ));
    }
    source.skipped_lines = Some(skipped);
    Ok(())
}

/// How many files of `source` to ask about: those the request reads, but for a
/// description or a preview only the ones that are opened anyway. With a
/// delimiter none: DuckDB is told to leave out nothing (`sql::view_sql`).
fn files_to_check(request: &DataRequest, statement: Option<&Value>, source: &DataSource) -> usize {
    let read = match statement {
        Some(statement) => sql::reads_table(statement, &source.name),
        None => {
            let table = request.args().table.as_deref();
            table.is_some_and(|table| table.eq_ignore_ascii_case(&source.name))
        }
    };
    if !read || source.format != Some(DataFormat::Csv) || source.delimiter.is_some() {
        return 0;
    }
    match request.operation() {
        DataOperation::Tables | DataOperation::Explain => 0,
        DataOperation::Describe | DataOperation::Preview => OPENED_FOR_COLUMNS,
        DataOperation::Summary | DataOperation::Query | DataOperation::Export => usize::MAX,
    }
}

/// The lines each file loses and its index, the fewest first. They are sorted
/// here because an ORDER BY would hold memory for every file.
fn skipped_per_file(
    connection: &Connection,
    files: &[&InputFile],
) -> Result<Vec<(u64, u64)>, DataError> {
    let asked = files.iter().enumerate().map(|(index, file)| {
        let path = sql_string(&file.uri);
        format!("SELECT SkipRows, {index} FROM sniff_csv({path})")
    });
    let asked = asked.collect::<Vec<_>>().join(" UNION ALL ");
    let whole = DataLimits {
        max_rows: files.len(),
        max_result_bytes: usize::MAX,
        ..DataLimits::default()
    };
    let mut counted = result::collect_complete(connection, &asked, &whole)?
        .iter()
        .map(|row| result::number(row.first()).zip(result::number(row.get(1))))
        .collect::<Option<Vec<_>>>()
        .ok_or(DataError::Engine("source schema"))?;
    counted.sort_unstable();
    Ok(counted)
}

#[cfg(test)]
#[path = "leading_lines_tests.rs"]
mod tests;
