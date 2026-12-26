//! What DuckDB decides about a CSV file and says only in `sniff_csv`: the leading
//! lines it leaves out as they do not fit the columns it settles on, what it takes
//! for a comment, and whether a date begins with its day or its month.
use super::{connection::Connection, result, sql};
use crate::domain::types::CellValue;
use crate::domain::types::dataset::{
    DataError, DataFormat, DataLimits, DataOperation, DataRequest, DataSource, InputFile,
};
use serde_json::Value;

/// Note in `source` what is not read or was guessed of the first of `files`.
/// DuckDB reads the others as it does that one or each in its own way, and a
/// question for every file would take longer than the read.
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
    let sniffed = sniff(connection, source, first)?;
    let skipped = sniffed.skipped;
    // A line that is not in the format given is an error, wherever it is.
    if skipped > 0 && (source.header.is_some() || source.delimiter.is_some()) {
        let source_name = source.name.clone();
        return Err(DataError::LeadingLines { source_name });
    }
    source.skipped_lines = (skipped > 0).then_some(skipped);
    if source.comment.is_none() {
        source.guessed_comment = sniffed.comment;
    }
    let date_format = sniffed.dates.in_another_order(&source.date_format);
    let timestamp_format = sniffed
        .timestamps
        .in_another_order(&source.timestamp_format);
    if date_format.is_some() || timestamp_format.is_some() {
        let mut other = source.clone();
        other.date_format = date_format.or(other.date_format);
        other.timestamp_format = timestamp_format.or(other.timestamp_format);
        let other = sniff(connection, &other, first)?;
        if source.date_format.is_none() {
            source.guessed_date_format = sniffed.dates.guessed(&other.dates);
        }
        if source.timestamp_format.is_none() {
            source.guessed_timestamp_format = sniffed.timestamps.guessed(&other.timestamps);
        }
    }
    source.file_count = files.len();
    Ok(())
}

struct Sniffed {
    skipped: u64,
    comment: Option<String>,
    dates: Written,
    timestamps: Written,
}

/// How dates are written, and the columns that have them.
struct Written {
    format: Option<String>,
    columns: Vec<String>,
}

impl Written {
    /// The format as [`in_another_order`] has it, unless one is `given`.
    fn in_another_order(&self, given: &Option<String>) -> Option<String> {
        let guess = self.format.as_deref().filter(|_| given.is_none())?;
        in_another_order(guess)
    }

    /// The format, if the dates of each column are dates in the `other` order too.
    /// One column that is none then settles the order of the file.
    fn guessed(self, other: &Self) -> Option<String> {
        let fits = |column| other.columns.contains(column);
        self.format
            .filter(|format| in_another_order(format).is_some() && self.columns.iter().all(fits))
    }
}

fn sniff(
    connection: &Connection,
    source: &DataSource,
    file: &InputFile,
) -> Result<Sniffed, DataError> {
    let question = sql::sniff_sql(source, file);
    let answer = result::collect_complete(connection, &question, &DataLimits::default())?;
    let answer = answer.first().ok_or(DataError::Engine("source schema"))?;
    let text = |at: usize| {
        answer
            .get(at)
            .and_then(CellValue::as_str)
            .map(str::to_owned)
    };
    // The question leaves out the types that the source gives its columns.
    let is_date = |kind: &str| {
        let kind = kind.to_ascii_uppercase();
        kind.starts_with("DATE") || kind.starts_with("TIMESTAMP")
    };
    let is_text = |column: &str| {
        let mut given = source.types.iter();
        given.any(|(name, kind)| name.eq_ignore_ascii_case(column) && !is_date(kind))
    };
    let written = |at: usize| -> Result<Written, DataError> {
        let columns = text(at + 1).and_then(|names| serde_json::from_str(&names).ok());
        let mut columns: Vec<String> = columns.ok_or(DataError::Engine("source schema"))?;
        columns.retain(|column| !is_text(column));
        let format = text(at).filter(|_| !columns.is_empty());
        Ok(Written { format, columns })
    };
    Ok(Sniffed {
        skipped: result::number(answer.first()).ok_or(DataError::Engine("source schema"))?,
        comment: text(1).filter(|text| text != "(empty)"),
        dates: written(2)?,
        timestamps: written(4)?,
    })
}

/// `%m/%d/%Y` for `%d/%m/%Y`, the other way round, and `%d/%m/%y` for `%y/%m/%d`:
/// the numbers that fit both do not say which it is. Nobody writes a day between a
/// year and a month, and a year of four digits is no day.
fn in_another_order(format: &str) -> Option<String> {
    let (first, rest) = format.split_at_checked(2)?;
    let other = match first {
        "%d" => "%m",
        "%m" | "%y" => "%d",
        _ => return None,
    };
    Some(format!("{other}{}", rest.replacen(other, first, 1)))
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
