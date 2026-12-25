//! What a read-only SQLite session does with a real file: the guard it cannot
//! be talked out of, the cells it keeps intact, and the bounds it stops at.
use super::*;
use crate::domain::types::database::{
    DbEncoding, DbFailure, DbOperation, DbOutcome, DbStatement, DbStopReason, InvalidDb,
    StatementEnd,
};

/// The error of a call, without asking the success type to be printable: a
/// result holds database cells, which never reach a log or a panic message.
fn failure<T>(result: Result<T, DbError>) -> DbError {
    match result {
        Err(error) => error,
        Ok(_) => panic!("the call succeeded"),
    }
}

fn number(digits: &str) -> CellValue {
    CellValue::Number(digits.to_owned())
}

/// A database file with one table, written through a separate connection so the
/// session under test never has a way to write.
async fn fixture(statements: &[&str]) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("app.sqlite3");
    let mut writer = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .connect()
        .await
        .expect("a writable database");
    for statement in statements {
        sqlx::query::<Sqlite>(AssertSqlSafe((*statement).to_owned()))
            .execute(&mut writer)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    writer.close().await.expect("a clean close");
    (directory, path)
}

/// The row count the file really holds, through a second read-only session.
async fn count_orders(path: &std::path::Path) -> String {
    let mut session = session(path).await;
    let result = session
        .query("SELECT count(*) FROM orders", &[], &DbLimits::default())
        .await
        .expect("one row");
    session.close().await;
    result.rows[0][0].as_str().expect("a text cell").to_owned()
}

async fn session(path: &std::path::Path) -> SqliteSession {
    SqliteSession::open(path, &DbLimits::default(), false)
        .await
        .expect("an open database")
}

const ORDERS: &[&str] = &[
    "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL)",
    "CREATE TABLE orders (
        id INTEGER PRIMARY KEY,
        customer_id INTEGER REFERENCES customers(id),
        status TEXT NOT NULL DEFAULT 'open',
        amount,
        note TEXT
     )",
    "INSERT INTO customers VALUES (1, 'ACME'), (2, '日本語')",
    "INSERT INTO orders VALUES
        (1, 1, 'open', 42, 'first'),
        (2, 2, 'paid', 1.5, NULL),
        (3, 1, 'void', 'not a number', '')",
];

#[tokio::test]
async fn db_sqlite_read_only_refuses_every_way_of_writing_and_leaves_no_file() {
    let (directory, path) = fixture(ORDERS).await;
    let before: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    let mut session = session(&path).await;
    let escapes = [
        "INSERT INTO orders VALUES (9, 1, 'open', 1, NULL)",
        "CREATE TABLE sneaky (id INTEGER)",
        "DROP TABLE orders",
        "VACUUM",
        "PRAGMA journal_mode = WAL",
        "ATTACH DATABASE 'new.sqlite3' AS other",
    ];
    for sql in escapes {
        let error = session.query(sql, &[], &DbLimits::default()).await;
        assert!(error.is_err(), "{sql} was accepted");
    }
    // `PRAGMA query_only = 0` is accepted and changes nothing: the file handle
    // is the guard, not the setting.
    let _ = session
        .query("PRAGMA query_only = 0", &[], &DbLimits::default())
        .await;
    assert!(
        session
            .query(
                "INSERT INTO orders VALUES (9, 1, 'open', 1, NULL)",
                &[],
                &DbLimits::default()
            )
            .await
            .is_err()
    );
    session.close().await;
    let after: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(before, after, "the read added a file to the directory");
}

#[tokio::test]
async fn db_sqlite_refuses_more_than_one_statement_and_statements_without_columns() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let limits = DbLimits::default();
    assert!(matches!(
        session.query("SELECT 1; SELECT 2", &[], &limits).await,
        Err(DbError::Invalid(InvalidDb::MultipleStatements))
    ));
    assert!(matches!(
        session
            .query("SELECT 1; DROP TABLE orders", &[], &limits)
            .await,
        Err(DbError::Invalid(InvalidDb::MultipleStatements))
    ));
    assert!(matches!(
        session.query("DELETE FROM orders", &[], &limits).await,
        Err(DbError::Invalid(InvalidDb::NoColumns))
    ));
    assert!(matches!(
        session.query("-- nothing here", &[], &limits).await,
        Err(DbError::Invalid(InvalidDb::EmptyStatement))
    ));
    // A string or a comment holding a semicolon is still one statement.
    assert!(
        session
            .query("SELECT ';' AS s /* ; */", &[], &limits)
            .await
            .is_ok()
    );
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_returns_every_storage_class_as_the_value_it_stored() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let result = session
        .query(
            "SELECT id, amount, note FROM orders ORDER BY id",
            &[],
            &DbLimits::default(),
        )
        .await
        .expect("three rows");
    assert_eq!(result.row_count, 3);
    assert_eq!(
        result.rows,
        vec![
            vec![number("1"), number("42"), "first".into()],
            // A REAL keeps its decimal point, so it is not read back as 1.
            vec![number("2"), number("1.5"), CellValue::Null],
            // A column declared without a type holds whatever was stored.
            vec![number("3"), "not a number".into(), "".into()],
        ]
    );
    let max = session
        .query(
            "SELECT 9223372036854775807 AS big, CAST('日本' AS BLOB) AS raw",
            &[],
            &DbLimits::default(),
        )
        .await
        .expect("one row");
    assert_eq!(max.rows[0][0], number("9223372036854775807"));
    assert_eq!(max.rows[0][1], "5pel5pys".into());
    assert_eq!(max.columns[0].encoding, None);
    assert_eq!(max.columns[1].encoding, Some(DbEncoding::Base64));
    session.close().await;
}

/// SQLite does not check that a TEXT value is UTF-8, so a column can hold
/// bytes `try_get::<String, _>` refuses. That is one value kurama could not
/// read, and it used to be reported as "the database connection ended during
/// the read" -- of a connection that is this process and never ended.
#[tokio::test]
async fn db_sqlite_names_a_value_it_cannot_read_instead_of_blaming_the_connection() {
    let (_directory, path) = fixture(&["CREATE TABLE t (v TEXT)"]).await;
    let mut session = session(&path).await;
    let error = session
        .query(
            "SELECT CAST(x'ff' AS TEXT) AS v FROM t UNION ALL SELECT CAST(x'ff' AS TEXT)",
            &[],
            &DbLimits::default(),
        )
        .await
        .err()
        .expect("a TEXT value that is not UTF-8 is not read");
    assert!(
        matches!(
            &error,
            DbError::Failed(DbFailure::UnreadableValue { column, .. })
                if column.to_string() == "v"
        ),
        "{error}"
    );
    assert!(
        !error.to_string().contains("connection ended"),
        "the connection is this process, and it did not end: {error}"
    );
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_names_the_columns_of_a_result_with_no_rows() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let result = session
        .query(
            "SELECT id, status FROM orders WHERE id = 999",
            &[],
            &DbLimits::default(),
        )
        .await
        .expect("an empty result");
    assert_eq!(result.row_count, 0);
    assert_eq!(
        result
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        ["id", "status"]
    );
    assert_eq!(result.columns[1].data_type.as_deref(), Some("TEXT"));
    assert!(!result.truncated());
    session.close().await;
}

/// The declared type does not say what is in a column: `STRING` stores
/// numbers, and a `UNION ALL` is named after one of its branches.
#[tokio::test]
async fn db_sqlite_says_what_each_column_is_stored_as() {
    let (_directory, path) = fixture(&[
        "CREATE TABLE t (n INTEGER, s STRING, d DATETIME, code TEXT, other NUMERIC, bytes BLOB, empty)",
        "INSERT INTO t VALUES (10, '10', '2024-03-01', '10', '10', x'00', NULL)",
        "INSERT INTO t VALUES (NULL, '9', '2024-03-02', '9', 'x', 'text', NULL)",
    ])
    .await;
    let mut session = session(&path).await;
    let result = session
        .query(
            "SELECT *, trim(code), n * 1.5, count(*) OVER () FROM t \
             UNION ALL SELECT 9, 9, 9, 9, 9, 9, NULL, 'x', 9, 9",
            &[],
            &DbLimits::default(),
        )
        .await
        .expect("a union");
    let (numbers, texts, mixed) = (
        Some(DbStorage::Numbers),
        Some(DbStorage::Texts),
        Some(DbStorage::Mixed),
    );
    let storages = |result: &DbResult| -> Vec<Option<DbStorage>> {
        result.columns.iter().map(|column| column.storage).collect()
    };
    assert_eq!(
        storages(&result),
        [
            numbers, numbers, mixed, mixed, mixed, mixed, None, texts, numbers, numbers
        ]
    );
    let table = session
        .query("SELECT * FROM t", &[], &DbLimits::default())
        .await
        .expect("a table");
    assert_eq!(
        storages(&table),
        [numbers, numbers, texts, texts, mixed, texts, None]
    );
    assert_eq!(table.columns[5].encoding, Some(DbEncoding::Base64));
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_keeps_columns_that_share_a_name() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let result = session
        .query("SELECT 1 AS a, 2 AS a", &[], &DbLimits::default())
        .await
        .expect("two columns");
    assert_eq!(result.columns.len(), 2);
    assert_eq!(result.rows[0], vec![number("1"), number("2")]);
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_binds_parameters_instead_of_interpolating_them() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let result = session
        .query(
            "SELECT id FROM orders WHERE status = ?",
            &[Some("paid".into())],
            &DbLimits::default(),
        )
        .await
        .expect("one row");
    assert_eq!(result.rows, vec![vec![number("2")]]);
    // A parameter is a value, never SQL.
    let result = session
        .query(
            "SELECT id FROM orders WHERE status = ?",
            &[Some("paid' OR '1'='1".into())],
            &DbLimits::default(),
        )
        .await
        .expect("no rows");
    assert_eq!(result.row_count, 0);
    // A null parameter stays null.
    let result = session
        .query(
            "SELECT id FROM orders WHERE note IS ?",
            &[None],
            &DbLimits::default(),
        )
        .await
        .expect("one row");
    assert_eq!(result.rows, vec![vec![number("2")]]);
    session.close().await;
}

/// SQLite takes a placeholder without a value for NULL, and so does the
/// driver, which also numbers `?` in its own way.
#[rstest::rstest]
#[case("status = ? OR status = ?", "takes 2 and got 1")]
#[case("status = ?2 OR status = ?1", "takes 2 and got 1")]
#[case("status = $2::text", "takes 2 and got 1")]
#[case("status = 'open'", "takes 0 and got 1")]
#[case("status = ?1 OR status = ?", "a placeholder that cannot be bound")]
#[case("status = :status", "a placeholder that cannot be bound")]
#[case("status = @status", "a placeholder that cannot be bound")]
#[case("status = $status", "a placeholder that cannot be bound")]
#[case("status = $0", "a placeholder that cannot be bound")]
#[tokio::test]
async fn db_sqlite_refuses_parameters_that_do_not_fit_the_placeholders(
    #[case] filter: &str,
    #[case] expected: &str,
) {
    let (_directory, path) = fixture(ORDERS).await;
    let limits = DbLimits::default();
    let params = [Some("open".to_owned())];
    let mut session = session(&path).await;
    let read = format!("SELECT id FROM orders WHERE {filter}");
    let error = failure(session.query(&read, &params, &limits).await);
    assert!(error.to_string().contains(expected), "{error}");
    session.close().await;

    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let change = [DbStatement {
        sql: format!("DELETE FROM orders WHERE {filter}"),
        params: params.to_vec(),
    }];
    let error = failure(writer.execute(&change, &limits, true, None).await);
    assert!(matches!(error, DbError::Invalid(_)), "{error}");
    writer.close().await;
    assert_eq!(count_orders(&path).await, "3");
}

#[tokio::test]
async fn db_sqlite_binds_a_numbered_parameter_wherever_it_stands() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let params = ["a", "b"].map(|param| Some(param.to_owned()));
    for sql in ["SELECT ?2, ?1, ?2", "SELECT $2, $1::text, $2"] {
        let result = session.query(sql, &params, &DbLimits::default()).await;
        let rows = result.expect("one row").rows;
        assert_eq!(rows, [["b".into(), "a".into(), "b".into()]], "{sql}");
    }
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_stops_at_the_row_and_byte_bounds_and_says_which() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let rows = session
        .query(
            "SELECT id FROM orders ORDER BY id",
            &[],
            &DbLimits {
                max_rows: 2,
                ..DbLimits::default()
            },
        )
        .await
        .expect("a bounded result");
    assert_eq!(rows.row_count, 2);
    assert!(rows.truncated());
    assert_eq!(rows.stop_reason(), Some(DbStopReason::MaxRows));
    let bytes = session
        .query(
            "SELECT id FROM orders ORDER BY id",
            &[],
            &DbLimits {
                max_result_bytes: 8,
                ..DbLimits::default()
            },
        )
        .await
        .expect("a bounded result");
    assert!(bytes.truncated());
    assert_eq!(bytes.stop_reason(), Some(DbStopReason::MaxResultBytes));
    assert!(bytes.result_bytes <= 8);
    // Exactly as many rows as the bound allows is not a truncation.
    let exact = session
        .query(
            "SELECT id FROM orders ORDER BY id",
            &[],
            &DbLimits {
                max_rows: 3,
                ..DbLimits::default()
            },
        )
        .await
        .expect("a full result");
    assert_eq!(exact.row_count, 3);
    assert!(!exact.truncated());
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_preview_pushes_the_row_bound_into_the_statement() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let limits = DbLimits {
        max_rows: 2,
        ..DbLimits::default()
    };
    let result = session
        .preview(None, "orders", &[], &limits)
        .await
        .expect("two rows");
    assert_eq!(result.row_count, 2);
    assert!(result.truncated());
    assert_eq!(result.stop_reason(), Some(DbStopReason::MaxRows));
    let projected = session
        .preview(Some("main"), "orders", &["status".into()], &limits)
        .await
        .expect("one column");
    assert_eq!(
        projected
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        ["status"]
    );
    // An identifier is quoted, never interpolated.
    assert!(
        session
            .preview(None, "orders\"; DROP TABLE orders --", &[], &limits)
            .await
            .is_err()
    );
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_describes_a_table_with_its_keys_and_references() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let result = session
        .describe(None, "orders")
        .await
        .expect("five columns");
    assert_eq!(
        result
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        [
            "column",
            "declared_type",
            "nullable",
            "has_default",
            "primary_key",
            "references"
        ]
    );
    assert_eq!(
        result.rows[0],
        vec![
            "id".into(),
            "INTEGER".into(),
            true.into(),
            false.into(),
            true.into(),
            CellValue::Null
        ]
    );
    assert_eq!(
        result.rows[1],
        vec![
            "customer_id".into(),
            "INTEGER".into(),
            true.into(),
            false.into(),
            false.into(),
            "customers.id".into()
        ]
    );
    // status is NOT NULL with a default; amount has no declared type.
    assert_eq!(result.rows[2][2], false.into());
    assert_eq!(result.rows[2][3], true.into());
    assert_eq!(result.rows[3][1], CellValue::Null);
    let missing = failure(session.describe(None, "nope").await);
    assert_eq!(
        missing.server().map(|error| error.next_operation()),
        Some(Some(DbOperation::Tables))
    );
    session.close().await;
}

/// `SELECT *` has them, and pragma_table_info leaves them out.
#[tokio::test]
async fn db_sqlite_describes_generated_columns_and_no_internal_one() {
    let (_directory, path) = fixture(&[
        "CREATE TABLE a (id INTEGER PRIMARY KEY)",
        "CREATE TABLE b (id INTEGER PRIMARY KEY)",
        "CREATE TABLE goods (price INTEGER, \
         tax INTEGER AS (price / 10), total INTEGER AS (price + tax) STORED, \
         part INTEGER REFERENCES a (id), FOREIGN KEY (part) REFERENCES b (id))",
        "CREATE VIRTUAL TABLE notes USING fts5 (body)",
    ])
    .await;
    let mut session = session(&path).await;
    for (table, expected) in [
        (
            "goods",
            vec![
                ("price", None),
                ("tax", None),
                ("total", None),
                ("part", Some("a.id, b.id")),
            ],
        ),
        ("notes", vec![("body", None)]),
    ] {
        let described = session.describe(None, table).await.expect("its columns");
        let columns: Vec<_> = described
            .rows
            .iter()
            .map(|row| (row[0].as_str().unwrap(), row[5].as_str()))
            .collect();
        assert_eq!(columns, expected);
    }
    let wanted = ["tax".to_owned(), "nope".to_owned()];
    let limits = DbLimits::default();
    let missing = session.preview(None, "goods", &wanted, &limits).await;
    let missing = failure(missing).to_string();
    let names = r#"the columns are "price", "tax", "total", "part""#;
    assert!(missing.contains(names), "{missing}");
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_lists_schemas_and_tables_one_page_at_a_time() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let schemas = session
        .schemas(&Page {
            after: None,
            limit: 10,
        })
        .await
        .expect("one schema");
    assert_eq!(schemas.result.rows[0][0], "main".into());
    assert!(schemas.next.is_none());

    let first = session
        .tables(
            None,
            &Page {
                after: None,
                limit: 1,
            },
        )
        .await
        .expect("one table");
    assert_eq!(
        first.result.rows,
        vec![vec!["main".into(), "customers".into(), "table".into()]]
    );
    let next = first.next.expect("a second page");
    assert_eq!(next, ("main".to_owned(), "customers".to_owned()));
    let second = session
        .tables(
            None,
            &Page {
                after: Some(next),
                limit: 1,
            },
        )
        .await
        .expect("the next table");
    assert_eq!(second.result.rows[0][1], "orders".into());
    assert!(second.next.is_none(), "the listing ended");
    // A schema that does not exist is a rejection, not an empty page.
    assert!(
        session
            .tables(
                Some("nope"),
                &Page {
                    after: None,
                    limit: 10
                }
            )
            .await
            .is_err()
    );
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_cancellation_ends_a_long_read_and_the_file_stays_readable() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let cancel = session.cancellation();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        cancel.store(true, Ordering::Relaxed);
    });
    let error = failure(
        session
            .query(
                "WITH RECURSIVE forever(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM forever) \
                 SELECT count(*) FROM forever",
                &[],
                &DbLimits::default(),
            )
            .await,
    );
    assert!(
        matches!(
            error,
            DbError::Failed(DbFailure::Interrupted {
                end: StatementEnd::Stopped
            })
        ),
        "{error}"
    );
    session.close().await;
}

/// The bound holds every row the statement reaches; the count it reports is
/// still its own.
#[tokio::test]
async fn db_sqlite_the_bound_holds_what_a_trigger_and_a_reference_change() {
    let (_directory, path) = fixture(&[
        "CREATE TABLE orders (id INTEGER PRIMARY KEY)",
        "CREATE TABLE items (id INTEGER REFERENCES orders ON DELETE CASCADE)",
        "CREATE TABLE log (note TEXT)",
        "CREATE TRIGGER kept AFTER DELETE ON orders BEGIN \
         INSERT INTO log VALUES ('gone'), ('again'); END",
        "INSERT INTO orders VALUES (1), (2)",
        "INSERT INTO items VALUES (1), (1), (2)",
    ])
    .await;
    let limits = DbLimits::default();
    let change = [DbStatement {
        sql: "DELETE FROM orders WHERE id = 1".to_owned(),
        params: vec![],
    }];
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let error = failure(writer.execute(&change, &limits, true, Some(4)).await);
    let expected = DbFailure::AffectedRowsLimit {
        index: 0,
        rows_affected: 5,
        max: 4,
        end: StatementEnd::RolledBack,
    };
    assert_eq!(error.to_string(), DbError::from(expected).to_string());
    assert_eq!(count_orders(&path).await, "2");

    let done = writer.execute(&change, &limits, true, Some(5)).await;
    assert_eq!(done.expect("within the bound")[0].rows_affected, 1);
    writer.close().await;
    assert_eq!(count_orders(&path).await, "1");
}

/// SQLite keeps the number of the last change, whatever ran after it.
#[tokio::test]
async fn db_sqlite_a_statement_that_changes_no_row_says_zero() {
    let (_directory, path) = fixture(&[
        "PRAGMA foreign_keys = ON",
        "CREATE TABLE orders (id INTEGER PRIMARY KEY)",
        "CREATE TABLE items (id INTEGER REFERENCES orders ON DELETE CASCADE)",
        "INSERT INTO orders VALUES (1), (2), (3)",
        "INSERT INTO items VALUES (1), (1), (1), (1)",
    ])
    .await;
    let limits = DbLimits::default();
    let statements = [
        ("DELETE FROM orders WHERE id > 1", 2),
        ("CREATE INDEX by_order ON items (id)", 0),
        ("PRAGMA user_version = 5", 0),
        ("SELECT id FROM items", 0),
        // The rows it reaches through the reference are not its own.
        ("DELETE FROM orders WHERE id = 1 RETURNING id", 1),
        ("DROP TABLE items", 0),
    ];
    let change = statements.map(|(sql, _)| DbStatement {
        sql: sql.to_owned(),
        params: vec![],
    });
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let done = writer.execute(&change, &limits, false, None).await;
    let affected: Vec<u64> = done
        .expect("a rolled back change")
        .iter()
        .map(|statement| statement.rows_affected)
        .collect();
    assert_eq!(affected, statements.map(|(_, rows)| rows));
    writer.close().await;
}

/// SQLite goes on to look for the next row while the ones it has are read. A
/// result that has all it may take does not wait for it.
#[tokio::test]
async fn db_sqlite_a_result_that_is_cut_does_not_wait_for_the_next_row() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let limits = DbLimits {
        max_rows: 1,
        ..DbLimits::default()
    };
    let no_third_row = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) \
                        SELECT i FROM n WHERE i < 3";
    let soon = Duration::from_secs(10);
    for sql in [no_third_row, "SELECT 'next'"] {
        let result = tokio::time::timeout(soon, session.query(sql, &[], &limits)).await;
        let result = result.expect("it ends").expect("one row");
        assert_eq!(result.row_count, 1, "{sql}");
    }
    assert!(!session.cancellation().load(Ordering::Relaxed));
    session.close().await;
}

/// The value is not one kurama can read, which only a decoder could say.
#[tokio::test]
async fn db_sqlite_a_value_over_the_bound_is_not_copied() {
    let (_directory, path) = fixture(ORDERS).await;
    let mut session = session(&path).await;
    let limits = DbLimits {
        max_result_bytes: 1000,
        ..DbLimits::default()
    };
    let unreadable = "CAST(CAST(zeroblob(5000) AS TEXT) || x'ff' AS TEXT)";
    let sql = format!("SELECT 'first' UNION ALL SELECT {unreadable}");
    let result = session.query(&sql, &[], &limits).await.expect("one row");
    assert_eq!(result.rows, [["first".into()]]);
    assert_eq!(result.stop_reason(), Some(DbStopReason::MaxResultBytes));
    session.close().await;
}

/// The driver reads 50 rows ahead when it is not told.
#[tokio::test]
async fn db_sqlite_holds_one_row_beside_the_one_it_reads() {
    let (_directory, path) = fixture(ORDERS).await;
    let session = session(&path).await;
    let connection = format!("{:?}", session.connection);
    assert!(connection.contains("row_channel_size: 1,"), "{connection}");
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_execute_keeps_a_change_only_when_it_was_told_to() {
    let (_directory, path) = fixture(ORDERS).await;
    let limits = DbLimits::default();
    let statement = |sql: &str, param: &str| DbStatement {
        sql: sql.to_owned(),
        params: vec![Some(param.to_owned())],
    };
    assert_eq!(count_orders(&path).await, "3");

    // A rollback runs every statement and keeps nothing.
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let done = writer
        .execute(
            &[statement("DELETE FROM orders WHERE status = ?", "void")],
            &limits,
            false,
            None,
        )
        .await
        .expect("a rolled back change");
    assert_eq!(writer.transaction().outcome, DbOutcome::RolledBack);
    writer.close().await;
    assert_eq!(done[0].rows_affected, 1);
    assert_eq!(done[0].index, 0);
    assert!(done[0].result.is_none(), "a DELETE returns no rows");
    assert_eq!(count_orders(&path).await, "3", "a rollback kept nothing");

    // A commit keeps it, and a statement that returns rows reports them.
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let done = writer
        .execute(
            &[
                statement("DELETE FROM orders WHERE status = ?", "void"),
                DbStatement {
                    sql: "SELECT count(*) AS left_over FROM orders".to_owned(),
                    params: vec![],
                },
            ],
            &limits,
            true,
            None,
        )
        .await
        .expect("a committed change");
    assert_eq!(writer.transaction().outcome, DbOutcome::Committed);
    writer.close().await;
    assert_eq!(done[1].result.as_ref().unwrap().rows[0][0], number("2"));
    assert_eq!(count_orders(&path).await, "2");
}

#[tokio::test]
async fn db_sqlite_execute_keeps_nothing_when_one_statement_fails_or_goes_too_far() {
    let (_directory, path) = fixture(ORDERS).await;
    let limits = DbLimits::default();
    let delete = DbStatement {
        sql: "DELETE FROM orders WHERE status = 'void'".to_owned(),
        params: vec![],
    };
    let broken = DbStatement {
        sql: "DELETE FROM nope".to_owned(),
        params: vec![],
    };
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let error = failure(
        writer
            .execute(&[delete.clone(), broken], &limits, true, None)
            .await,
    );
    assert!(error.server().is_some(), "{error}");
    assert_eq!(writer.transaction().outcome, DbOutcome::RolledBack);
    writer.close().await;

    // The row bound catches a change that reaches further than it should.
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let error = failure(
        writer
            .execute(
                &[DbStatement {
                    sql: "DELETE FROM orders".to_owned(),
                    params: vec![],
                }],
                &limits,
                true,
                Some(1),
            )
            .await,
    );
    assert!(
        matches!(
            error,
            DbError::Failed(DbFailure::AffectedRowsLimit {
                index: 0,
                rows_affected: 3,
                max: 1,
                end: StatementEnd::RolledBack,
            })
        ),
        "{error}"
    );
    writer.close().await;

    let mut session = session(&path).await;
    let left = session
        .query("SELECT count(*) FROM orders", &[], &limits)
        .await
        .expect("one row");
    assert_eq!(left.rows[0][0], number("3"), "neither change was kept");
    session.close().await;
}

#[tokio::test]
async fn db_sqlite_counts_a_returning_change_past_the_rows_a_caller_sees() {
    let (_directory, path) = fixture(ORDERS).await;
    // A display bound must not let a large change through: the rows past it
    // are counted even though they are not shown.
    let limits = DbLimits {
        max_rows: 1,
        ..DbLimits::default()
    };
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let error = failure(
        writer
            .execute(
                &[DbStatement {
                    sql: "DELETE FROM orders RETURNING id".to_owned(),
                    params: vec![],
                }],
                &limits,
                true,
                Some(2),
            )
            .await,
    );
    assert!(
        matches!(
            error,
            DbError::Failed(DbFailure::AffectedRowsLimit {
                rows_affected: 3,
                max: 2,
                ..
            })
        ),
        "{error}"
    );
    writer.close().await;
    assert_eq!(count_orders(&path).await, "3", "nothing was kept");
}

/// The progress handler sees a stop only while a statement is busy, so one that
/// came during a wait or a short statement is read before the next step.
#[tokio::test]
async fn db_sqlite_a_change_that_was_stopped_runs_nothing_further() {
    let (_directory, path) = fixture(ORDERS).await;
    let limits = DbLimits::default();
    let delete = DbStatement {
        sql: "DELETE FROM orders".to_owned(),
        params: vec![],
    };
    // Before the statement, and before a COMMIT with nothing left to run.
    for (change, commit) in [(vec![delete], false), (vec![], true)] {
        let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
        writer.cancellation().store(true, Ordering::Relaxed);
        let error = failure(writer.execute(&change, &limits, commit, None).await);
        assert!(
            matches!(
                error,
                DbError::Failed(DbFailure::Interrupted {
                    end: StatementEnd::RolledBack
                })
            ),
            "{error}"
        );
        writer.close().await;
        assert_eq!(count_orders(&path).await, "3");
    }
}

/// The driver kept the columns of a text it had seen before.
#[tokio::test]
async fn db_sqlite_a_statement_said_twice_sees_the_table_as_it_is_now() {
    let (_directory, path) = fixture(&["CREATE TABLE t (a)", "INSERT INTO t VALUES (1)"]).await;
    let limits = DbLimits::default();
    let again = "SELECT * FROM t";
    let change = [again, "ALTER TABLE t ADD COLUMN b DEFAULT 2", again].map(|sql| DbStatement {
        sql: sql.to_owned(),
        params: vec![],
    });
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let done = writer.execute(&change, &limits, true, None).await;
    let done = done.unwrap_or_else(|error| panic!("{error}"));
    writer.close().await;
    let rows = |index: usize| done[index].result.as_ref().map(|result| &result.rows);
    assert_eq!(rows(0), Some(&vec![vec![number("1")]]));
    assert_eq!(rows(2), Some(&vec![vec![number("1"), number("2")]]));
}

/// SQLite ends the transaction itself where it stops a change, and on
/// `OR ROLLBACK`. Its lock is gone with it.
#[rstest::rstest]
#[case::conflict("INSERT OR ROLLBACK INTO orders (id) VALUES (9), (1)", "UNIQUE")]
#[case::stop(
    "INSERT INTO orders (id) WITH RECURSIVE n(i) AS (SELECT 10 UNION ALL SELECT i + 1 FROM n) \
     SELECT i FROM n",
    "interrupted"
)]
#[tokio::test]
async fn db_sqlite_a_change_it_rolled_back_itself_is_rolled_back(
    #[case] sql: &str,
    #[case] failed: &str,
) {
    let (_directory, path) = fixture(ORDERS).await;
    let limits = DbLimits::default();
    let change = ["DELETE FROM orders WHERE id = 2", sql].map(|sql| DbStatement {
        sql: sql.to_owned(),
        params: vec![],
    });
    let mut writer = SqliteSession::open(&path, &limits, true).await.unwrap();
    let stop = writer.cancellation();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        stop.store(true, Ordering::Relaxed);
    });
    let error = failure(writer.execute(&change, &limits, true, None).await);
    assert!(error.to_string().contains(failed), "{error}");
    assert_eq!(writer.transaction().outcome, DbOutcome::RolledBack);
    writer.close().await;
    assert_eq!(count_orders(&path).await, "3");
}

/// A second writer keeps the change from starting, and a reader that is not
/// done keeps its COMMIT out.
#[rstest::rstest]
#[case("BEGIN IMMEDIATE", DbOutcome::NotStarted)]
#[case("BEGIN; SELECT count(*) FROM orders", DbOutcome::RolledBack)]
#[tokio::test]
async fn db_sqlite_a_file_another_process_holds_is_a_failure_that_wrote_nothing(
    #[case] held: &'static str,
    #[case] left: DbOutcome,
) {
    let (_directory, path) = fixture(ORDERS).await;
    let mut holder = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .expect("another process");
    sqlx::raw_sql(held)
        .execute(&mut holder)
        .await
        .expect("it takes its lock");

    // The wait is the query deadline, so this one gives up in a second.
    let limits = DbLimits {
        query_timeout_secs: 1,
        ..DbLimits::default()
    };
    let mut writer = SqliteSession::open(&path, &limits, true)
        .await
        .expect("opening is not blocked by the lock");
    let waited = std::time::Instant::now();
    let error = failure(
        writer
            .execute(
                &[DbStatement {
                    sql: "DELETE FROM orders".to_owned(),
                    params: vec![],
                }],
                &limits,
                true,
                None,
            )
            .await,
    );
    assert_eq!(writer.transaction().outcome, left);
    writer.close().await;
    assert!(
        matches!(error, DbError::Failed(DbFailure::Locked)),
        "{error}"
    );
    assert!(
        error.read_only_retry(),
        "a lock it never got is a failure that wrote nothing"
    );
    assert!(
        waited.elapsed() >= std::time::Duration::from_millis(500),
        "it waited for the lock rather than giving up at once"
    );

    sqlx::query("ROLLBACK")
        .execute(&mut holder)
        .await
        .expect("the holder lets go");
    holder.close().await.expect("a clean close");
    assert_eq!(count_orders(&path).await, "3", "nothing was written");
}

#[tokio::test]
async fn db_sqlite_refuses_a_missing_file_and_a_file_that_is_not_a_database() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let missing = directory.path().join("absent.sqlite3");
    assert!(matches!(
        SqliteSession::open(&missing, &DbLimits::default(), false).await,
        Err(DbError::Invalid(InvalidDb::FileUnavailable))
    ));
    assert!(!missing.exists(), "opening created the file");

    let text = directory.path().join("notes.txt");
    std::fs::write(&text, b"this is not a database").expect("a text file");
    let error = failure(SqliteSession::open(&text, &DbLimits::default(), false).await);
    assert!(
        matches!(error, DbError::Invalid(InvalidDb::NotADatabase)),
        "{error:?} / {error}"
    );
}
