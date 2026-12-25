//! Read a result stream up to the bounds the caller asked for, whatever engine
//! produced it, and build the result envelope from what was read.
use crate::domain::types::CellValue;
use crate::domain::types::database::{
    DbColumn, DbEncoding, DbError, DbLimits, DbResult, DbStopReason, DbStorage,
};
use base64::Engine as _;
use futures_util::{Stream, TryStreamExt};
use sqlx::Either;

/// What a prepared statement says about one of its columns, before any row has
/// arrived. An empty result still has to name its columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub data_type: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Cell {
    pub value: CellValue,
    /// Whether it had to be base64 to stay intact.
    pub encoding: Option<DbEncoding>,
    /// `None` for an engine that types its columns.
    pub storage: Option<DbStorage>,
}

impl Cell {
    pub fn new(value: CellValue) -> Self {
        Self {
            value,
            encoding: None,
            storage: None,
        }
    }

    pub fn bytes(bytes: &[u8]) -> Self {
        Self {
            encoding: Some(DbEncoding::Base64),
            ..Self::new(
                base64::engine::general_purpose::STANDARD
                    .encode(bytes)
                    .into(),
            )
        }
    }
}

/// Read rows until the stream ends or a bound is reached. The bound that
/// stopped it is named, so a caller can tell a full window from a cut answer.
///
/// An engine answers with rows and, behind them, how many rows were changed;
/// this gives the sum of those numbers. A change is read `to_the_end`: what is
/// past the display bound is not kept, and still ran.
///
/// Where the engine names no columns before the statement runs, `name_columns`
/// takes them from the first row. Of several results the first one is shown.
pub async fn read<R, S>(
    stream: S,
    mut columns: Vec<ColumnInfo>,
    name_columns: impl Fn(&R) -> Vec<ColumnInfo>,
    limits: &DbLimits,
    decode: impl Fn(&R, usize, &str, usize) -> Result<Option<Cell>, DbError>,
    to_the_end: bool,
) -> Result<(DbResult, u64), DbError>
where
    S: Stream<Item = Result<Either<u64, R>, DbError>>,
{
    let mut encodings = vec![None; columns.len()];
    let mut storages: Vec<Option<DbStorage>> = vec![None; columns.len()];
    let mut rows: Vec<Vec<CellValue>> = vec![];
    let mut result_bytes = 0;
    let mut stop_reason: Option<DbStopReason> = None;
    let mut rows_affected = 0;
    let mut is_shown = false;
    let mut stream = std::pin::pin!(stream);
    while let Some(answer) = stream.try_next().await? {
        let row = match answer {
            Either::Left(changed) => {
                rows_affected += changed;
                is_shown = !columns.is_empty();
                continue;
            }
            Either::Right(row) => row,
        };
        if is_shown || stop_reason.is_some() {
            continue;
        }
        if columns.is_empty() {
            columns = name_columns(&row);
            encodings.resize(columns.len(), None);
            storages.resize(columns.len(), None);
        }
        if rows.len() >= limits.max_rows {
            stop_reason = Some(DbStopReason::MaxRows);
            if to_the_end {
                continue;
            }
            break;
        }
        let mut values = Vec::with_capacity(columns.len());
        // `[`, and after each value a comma or `]`.
        let mut with_row = result_bytes + 1;
        for (index, column) in columns.iter().enumerate() {
            let room = limits.max_result_bytes.saturating_sub(with_row);
            let Some(cell) = decode(&row, index, &column.name, room)? else {
                break;
            };
            with_row += json_bytes(&cell.value) + 1;
            encodings[index] = encodings[index].or(cell.encoding);
            if let Some(storage) = cell.storage {
                let seen = storages[index].get_or_insert(storage);
                if *seen != storage {
                    *seen = DbStorage::Mixed;
                }
            }
            values.push(cell.value);
        }
        if values.len() < columns.len() || with_row > limits.max_result_bytes {
            stop_reason = Some(DbStopReason::MaxResultBytes);
            if to_the_end {
                continue;
            }
            break;
        }
        result_bytes = with_row;
        rows.push(values);
    }
    Ok((
        DbResult::new(
            columns
                .into_iter()
                .zip(encodings)
                .zip(storages)
                .map(|((column, encoding), storage)| DbColumn {
                    name: column.name,
                    data_type: column.data_type,
                    encoding,
                    storage,
                })
                .collect(),
            rows,
            stop_reason,
            result_bytes,
        ),
        rows_affected,
    ))
}

/// A result kurama built itself out of text cells: a catalog listing, or the
/// columns of a table.
pub fn text_result(columns: &[&str], rows: Vec<Vec<CellValue>>) -> DbResult {
    let result_bytes = rows.iter().map(json_bytes).sum();
    DbResult::new(
        columns
            .iter()
            .map(|name| DbColumn {
                name: (*name).to_owned(),
                data_type: None,
                encoding: None,
                storage: None,
            })
            .collect(),
        rows,
        None,
        result_bytes,
    )
}

fn json_bytes(value: &impl serde::Serialize) -> usize {
    serde_json::to_string(value).map_or(0, |text| text.len())
}

/// Whether a value of `length` bytes, as the database sent it, is longer than
/// the `room` that is left. It is asked before the value is copied.
///
/// A value is at least as long in the result as it is raw, but for a number: a
/// BIGINT is eight bytes and a DECIMAL of zeros up to 65, and both can print
/// as one digit.
pub fn is_too_long(length: usize, room: usize) -> bool {
    length > room.saturating_add(64)
}

/// Cut a listing that asked for one row past its bound into a page and the key
/// the next page starts after.
pub fn paged<T>(
    mut rows: Vec<T>,
    limit: usize,
    columns: &[&str],
    cell: impl Fn(&T) -> Vec<CellValue>,
    key: impl Fn(&T) -> (String, String),
) -> super::Listing {
    let next = (rows.len() > limit).then(|| {
        rows.truncate(limit);
        key(rows.last().expect("a full page has a last row"))
    });
    let values: Vec<Vec<CellValue>> = rows.iter().map(&cell).collect();
    super::Listing {
        result: text_result(columns, values),
        next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Answer = Result<Either<u64, usize>, DbError>;

    fn rows(count: usize) -> impl Stream<Item = Answer> {
        let rows = (0..count).map(Either::Right);
        futures_util::stream::iter(rows.chain([Either::Left(count as u64)]).map(Ok))
    }

    async fn collect(
        stream: impl Stream<Item = Answer>,
        columns: Vec<ColumnInfo>,
        limits: &DbLimits,
        decode: impl Fn(&usize, usize, &str, usize) -> Result<Option<Cell>, DbError>,
    ) -> Result<DbResult, DbError> {
        let read = read(stream, columns, |_| one_column(), limits, decode, false);
        read.await.map(|(result, _)| result)
    }

    fn one_column() -> Vec<ColumnInfo> {
        vec![ColumnInfo {
            name: "n".into(),
            data_type: Some("INT".into()),
        }]
    }

    fn decode(
        row: &usize,
        _index: usize,
        _name: &str,
        _room: usize,
    ) -> Result<Option<Cell>, DbError> {
        Ok(Some(Cell::new(row.to_string().into())))
    }

    #[tokio::test]
    async fn db_rows_stop_at_the_bound_that_was_reached_first() {
        let limits = |max_rows, max_result_bytes| DbLimits {
            max_rows,
            max_result_bytes,
            ..DbLimits::default()
        };
        let full = collect(rows(3), one_column(), &limits(3, 1000), decode)
            .await
            .unwrap();
        assert_eq!(full.row_count, 3);
        assert!(
            !full.truncated(),
            "as many rows as the bound allows is not a cut"
        );
        assert_eq!(full.rows[0], vec!["0".into()]);

        let cut = collect(rows(4), one_column(), &limits(2, 1000), decode)
            .await
            .unwrap();
        assert_eq!(cut.row_count, 2);
        assert_eq!(cut.stop_reason(), Some(DbStopReason::MaxRows));

        let bytes = collect(rows(4), one_column(), &limits(9, 8), decode)
            .await
            .unwrap();
        assert_eq!(bytes.stop_reason(), Some(DbStopReason::MaxResultBytes));
        assert!(bytes.result_bytes <= 8);
    }

    /// `["0","0"]` is nine bytes. A cell is told what is left of the bound
    /// when the ones before it are in.
    #[tokio::test]
    async fn db_rows_tell_a_cell_what_is_left_and_stop_where_it_does_not_fit() {
        let two_columns = || [one_column(), one_column()].concat();
        let limits = |max_result_bytes| DbLimits {
            max_result_bytes,
            ..DbLimits::default()
        };
        let rooms = std::cell::RefCell::new(vec![]);
        let measured = |row: &usize, index: usize, name: &str, room: usize| {
            rooms.borrow_mut().push(room);
            decode(row, index, name, room)
        };
        let whole = collect(rows(2), two_columns(), &limits(18), measured)
            .await
            .unwrap();
        assert_eq!((whole.row_count, whole.result_bytes), (2, 18));
        assert!(!whole.truncated());
        assert_eq!(*rooms.borrow(), [17, 13, 8, 4]);
        assert_eq!(whole.result_bytes, json_bytes(&whole.rows[0]) * 2);

        let over = |row: &usize, index: usize, name: &str, room: usize| {
            if (*row, index) == (1, 1) {
                return Ok(None);
            }
            decode(row, index, name, room)
        };
        let cut = collect(rows(3), two_columns(), &limits(1000), over)
            .await
            .unwrap();
        assert_eq!((cut.row_count, cut.result_bytes), (1, 9));
        assert_eq!(cut.stop_reason(), Some(DbStopReason::MaxResultBytes));
    }

    #[test]
    fn db_rows_leave_out_a_long_value_and_never_one_that_fits() {
        let mebibyte = 1024 * 1024;
        assert!(is_too_long(mebibyte, 1000));
        // A zero DECIMAL(65) ZEROFILL is `0`.
        assert!(!is_too_long(65, 1));
        assert!(!is_too_long(mebibyte, mebibyte));
        assert!(!is_too_long(8, 0));
        assert!(!is_too_long(8, usize::MAX));
    }

    #[tokio::test]
    async fn db_rows_name_the_columns_of_an_empty_result() {
        let empty = collect(rows(0), one_column(), &DbLimits::default(), decode)
            .await
            .unwrap();
        assert_eq!(empty.row_count, 0);
        assert_eq!(empty.columns[0].name, "n");
        assert_eq!(empty.columns[0].data_type.as_deref(), Some("INT"));
        assert_eq!(empty.columns[0].encoding, None);
    }

    #[tokio::test]
    async fn db_rows_mark_a_column_base64_when_one_of_its_cells_is_binary() {
        let binary = |row: &usize, _: usize, _: &str, _: usize| {
            Ok(Some(if *row == 1 {
                Cell::bytes(&[0, 1, 2])
            } else {
                Cell::new("plain".into())
            }))
        };
        let result = collect(rows(3), one_column(), &DbLimits::default(), binary)
            .await
            .unwrap();
        assert_eq!(result.columns[0].encoding, Some(DbEncoding::Base64));
        assert_eq!(result.rows[1], vec!["AAEC".into()]);
    }

    #[tokio::test]
    async fn db_rows_count_every_row_of_a_change_even_past_the_bound() {
        let limits = DbLimits {
            max_rows: 1,
            ..DbLimits::default()
        };
        let named = |_: &usize| one_column();
        let (result, changed) = read(rows(5), one_column(), named, &limits, decode, true)
            .await
            .unwrap();
        assert_eq!(result.row_count, 1, "one row is what a caller sees");
        assert!(result.truncated());
        assert_eq!(
            changed, 5,
            "a display bound must not let a large change through a small one"
        );
    }

    /// A procedure answers with several results, and the last word of each is a
    /// number of rows. MySQL names no columns before it runs one.
    #[tokio::test]
    async fn db_rows_show_the_first_result_that_has_rows() {
        use Either::{Left, Right};
        let answers = [Left(0), Right(1), Right(2), Left(1), Right(9), Left(3)];
        let stream = futures_util::stream::iter(answers.map(Ok));
        let named = |_: &usize| one_column();
        let (result, changed) = read(stream, vec![], named, &DbLimits::default(), decode, true)
            .await
            .unwrap();
        assert_eq!(result.columns[0].name, "n");
        assert_eq!(result.rows, [["1".into()], ["2".into()]]);
        assert_eq!(changed, 4);
    }

    #[test]
    fn db_rows_page_on_the_row_past_the_bound() {
        let items = vec![("main", "a"), ("main", "b"), ("main", "c")];
        let cell = |row: &(&str, &str)| vec![row.0.into(), row.1.into()];
        let key = |row: &(&str, &str)| (row.0.to_owned(), row.1.to_owned());
        let page = paged(items.clone(), 2, &["schema", "name"], cell, key);
        assert_eq!(page.result.row_count, 2);
        assert_eq!(page.next, Some(("main".to_owned(), "b".to_owned())));
        let last = paged(items[..2].to_vec(), 2, &["schema", "name"], cell, key);
        assert_eq!(last.result.row_count, 2);
        assert_eq!(last.next, None, "a page that is not full ends the listing");
    }
}
