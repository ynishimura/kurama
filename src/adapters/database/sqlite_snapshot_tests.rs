//! What a snapshot reads of a real file, and what it leaves beside it.
use super::super::sqlite::{StoredValue, stored_value};
use super::*;
use crate::domain::types::database::{DbFailure, InvalidDb};
use sqlx::ConnectOptions;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

async fn writer(path: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(path);
    options.create_if_missing(true).connect().await.unwrap()
}

async fn run(connection: &mut SqliteConnection, statements: &'static str) {
    sqlx::raw_sql(statements).execute(connection).await.unwrap();
}

/// A closed file with what `statements` put there.
async fn file(statements: &'static str) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shop.db");
    let mut writer = writer(&path).await;
    run(&mut writer, statements).await;
    writer.close().await.unwrap();
    (directory, path)
}

async fn open(path: &Path) -> SqliteSnapshot {
    let opened = SqliteSnapshot::open(path, Arc::default()).await;
    opened.unwrap_or_else(|error| panic!("{error}"))
}

async fn count(snapshot: &mut SqliteSnapshot, table: &str) -> usize {
    let rows: Vec<_> = snapshot.rows(table, None).try_collect().await.unwrap();
    rows.len()
}

fn files_in(directory: &tempfile::TempDir) -> Vec<String> {
    let entries = std::fs::read_dir(directory.path()).unwrap();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn data_the_kind_of_a_sqlite_column_is_what_every_value_of_it_is() {
    let (_directory, path) = file(
        "CREATE TABLE t (i INT, whole, n, long_n, s, b, mixed, day DATE, none INT, untyped);
         INSERT INTO t VALUES (1, 9007199254740993, 1, 9007199254740993, '1', x'00', 1, '2026-12-26', NULL, NULL);
         INSERT INTO t VALUES (NULL, 2, 1.5, 1.5, '', x'', 'a', '2026-12-27', NULL, NULL);",
    )
    .await;
    let mut snapshot = open(&path).await;
    let columns = snapshot.columns("t", None).await.unwrap();
    let kinds: Vec<_> = columns
        .iter()
        .map(|column| (column.name.as_str(), column.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("i", ColumnKind::Integers),
            ("whole", ColumnKind::Integers),
            ("n", ColumnKind::Numbers),
            // A DOUBLE has no 2^53 + 1.
            ("long_n", ColumnKind::Mixed),
            ("s", ColumnKind::Texts),
            ("b", ColumnKind::Blobs),
            ("mixed", ColumnKind::Mixed),
            ("day", ColumnKind::Texts),
            ("none", ColumnKind::Integers),
            ("untyped", ColumnKind::Texts),
        ]
    );
    let rows: Vec<_> = snapshot.rows("t", None).try_collect().await.unwrap();
    let value = |row: usize, column: usize| stored_value(&rows[row], column, "").unwrap();
    assert_eq!(value(0, 1), StoredValue::Integer(9_007_199_254_740_993));
    assert_eq!(value(1, 0), StoredValue::Null);
    assert_eq!(value(1, 2), StoredValue::Real(1.5));
    assert_eq!(value(0, 4), StoredValue::Text("1"));
    assert_eq!(value(0, 5), StoredValue::Blob(&[0]));
}

/// `n` is made of `i`, and the virtual table has columns that `*` leaves out.
#[tokio::test]
async fn data_the_columns_of_a_sqlite_table_are_the_ones_of_its_rows() {
    let (_directory, path) = file(
        "CREATE TABLE t (i INT, n AS (i || 'a'), \"\", s TEXT); INSERT INTO t VALUES (1, 2.5, 'z');
         CREATE VIEW v AS SELECT i, s AS i, * FROM t; CREATE VIRTUAL TABLE f USING fts5(body);
         INSERT INTO f VALUES ('text')",
    )
    .await;
    let mut snapshot = open(&path).await;
    for (table, names) in [
        ("t", &["i", "n", "column2", "s"][..]),
        ("v", &["i", "i:1", "i:2", "n", "column4", "s"]),
        ("f", &["body"]),
    ] {
        let columns = snapshot.columns(table, None).await.unwrap();
        let found: Vec<_> = columns.iter().map(|column| &column.name).collect();
        assert_eq!(found, names);
        let row = snapshot
            .rows(table, None)
            .try_next()
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.len(), names.len(), "{table}");
        for (index, column) in columns.iter().enumerate() {
            let kind = match stored_value(&row, index, "").unwrap() {
                StoredValue::Integer(_) => ColumnKind::Integers,
                StoredValue::Real(_) => ColumnKind::Numbers,
                StoredValue::Text(_) => ColumnKind::Texts,
                value => panic!("{value:?}"),
            };
            assert_eq!(column.kind, kind, "{table}.{}", column.name);
        }
    }
}

/// The first rows decide what the columns of the first rows are.
#[tokio::test]
async fn data_the_first_rows_of_a_sqlite_table_are_read_alone() {
    let (_directory, path) =
        file("CREATE TABLE t (id); INSERT INTO t VALUES (1), (2), ('three'), (4)").await;
    let mut snapshot = open(&path).await;
    for (first, kind, count) in [
        (Some(2), ColumnKind::Integers, 2),
        (Some(3), ColumnKind::Mixed, 3),
        (Some(9), ColumnKind::Mixed, 4),
        (None, ColumnKind::Mixed, 4),
    ] {
        assert_eq!(snapshot.columns("t", first).await.unwrap()[0].kind, kind);
        let rows: Vec<_> = snapshot.rows("t", first).try_collect().await.unwrap();
        assert_eq!(rows.len(), count);
    }
}

#[test]
fn data_an_empty_sqlite_column_is_what_it_was_declared() {
    for (declared, kind) in [
        ("INTEGER", ColumnKind::Integers),
        ("BIGINT UNSIGNED", ColumnKind::Integers),
        ("REAL", ColumnKind::Numbers),
        ("DECIMAL(10,2)", ColumnKind::Numbers),
        ("VARCHAR(20)", ColumnKind::Texts),
        ("DATETIME", ColumnKind::Texts),
        ("", ColumnKind::Texts),
    ] {
        assert_eq!(column_kind("null", declared), kind, "{declared}");
        assert_eq!(column_kind("", declared), kind, "{declared}");
    }
}

#[tokio::test]
async fn data_a_sqlite_table_and_its_columns_can_have_any_name() {
    let (_directory, path) =
        file("CREATE TABLE \"a`b\"\"c.d\" (\"x`y\"\"\", \"select\"); INSERT INTO \"a`b\"\"c.d\" VALUES (1, 'z')").await;
    let mut snapshot = open(&path).await;
    assert_eq!(snapshot.tables().await.unwrap(), ["a`b\"c.d"]);
    let columns = snapshot.columns("a`b\"c.d", None).await.unwrap();
    assert_eq!(columns[0].name, "x`y\"");
    assert_eq!(columns[0].kind, ColumnKind::Integers);
    assert_eq!(count(&mut snapshot, "a`b\"c.d").await, 1);
}

/// SQLite reads such a file through a `-wal` and a `-shm` that it makes, and does not
/// always take them away.
#[tokio::test]
async fn data_a_sqlite_file_at_rest_in_wal_mode_is_read_without_a_journal() {
    let (directory, path) =
        file("PRAGMA journal_mode = WAL; CREATE TABLE t (id); INSERT INTO t VALUES (1), (2)").await;
    assert_eq!(files_in(&directory), ["shop.db"]);
    let mut snapshot = open(&path).await;
    assert_eq!(count(&mut snapshot, "t").await, 2);
    assert_eq!(files_in(&directory), ["shop.db"]);
    assert!(!snapshot.is_locked);
    snapshot.close().await;
    assert_eq!(files_in(&directory), ["shop.db"]);
}

/// What is committed is read, wherever it is, and stays what is read. The writer does
/// not wait.
#[tokio::test]
async fn data_a_sqlite_file_with_a_writer_is_read_as_it_was_at_one_moment() {
    let (_directory, path) = file("PRAGMA journal_mode = WAL; CREATE TABLE t (id)").await;
    let mut writer = writer(&path).await;
    run(&mut writer, "INSERT INTO t VALUES (1), (2)").await;
    let mut snapshot = open(&path).await;
    assert!(snapshot.is_locked);
    assert_eq!(snapshot.tables().await.unwrap(), ["t"]);
    run(
        &mut writer,
        "INSERT INTO t VALUES (3); PRAGMA wal_checkpoint; CREATE TABLE u (id)",
    )
    .await;
    assert_eq!(count(&mut snapshot, "t").await, 2);
    assert_eq!(snapshot.tables().await.unwrap(), ["t"]);
    snapshot.close().await;
    assert_eq!(count(&mut open(&path).await, "t").await, 3);
}

#[tokio::test]
async fn data_a_sqlite_file_that_cannot_be_read_says_why() {
    let error = |opened: Result<SqliteSnapshot, DbError>| match opened {
        Err(error) => error,
        Ok(_) => panic!("the file opened"),
    };
    let directory = tempfile::tempdir().unwrap();
    let text = directory.path().join("text.db");
    std::fs::write(
        &text,
        "no database, and longer than the header of one\n".repeat(9),
    )
    .unwrap();
    let opened = SqliteSnapshot::open(&text, Arc::default()).await;
    assert!(matches!(
        error(opened),
        DbError::Invalid(InvalidDb::NotADatabase)
    ));
    let (_directory, path) = file("CREATE TABLE t (id)").await;
    let mut writer = writer(&path).await;
    run(&mut writer, "BEGIN EXCLUSIVE").await;
    let opened = SqliteSnapshot::open(&path, Arc::default()).await;
    assert!(matches!(error(opened), DbError::Failed(DbFailure::Locked)));
}

#[tokio::test]
async fn data_a_stopped_read_of_a_sqlite_file_ends() {
    let (_directory, path) = file(
        "CREATE TABLE t AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n LIMIT 99999) SELECT i FROM n",
    )
    .await;
    let stop = Arc::new(AtomicBool::default());
    let opened = SqliteSnapshot::open(&path, stop.clone()).await;
    let mut snapshot = opened.unwrap_or_else(|error| panic!("{error}"));
    stop.store(true, Ordering::Relaxed);
    assert!(matches!(
        snapshot.columns("t", None).await.map(|_| ()),
        Err(DbError::Failed(DbFailure::Interrupted { .. }))
    ));
}
