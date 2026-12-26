//! What a statement over a real SQLite file reads, and what the engine may do.
use super::super::{Analysis, ScannedColumns, execute};
use super::*;
use crate::domain::types::dataset::{DataArgs, DataLimits, DataRequest};
use serde_json::{Value, json};
use sqlx::{ConnectOptions, Connection as _};
use std::sync::Arc;

/// The analysis of a file `shop.db` with what `statements` put there.
async fn shop(statements: &'static str, request: DataRequest) -> (tempfile::TempDir, Analysis) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shop.db");
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
    let mut writer = options.create_if_missing(true).connect().await.unwrap();
    sqlx::raw_sql(statements)
        .execute(&mut writer)
        .await
        .unwrap();
    writer.close().await.unwrap();
    let source = json!({"name": "shop", "path": path, "format": "sqlite"});
    let analysis = Analysis {
        sources: vec![serde_json::from_value(source).unwrap()],
        files: vec![crate::adapters::data_inputs::local_file("shop", &path).unwrap()],
        limits: DataLimits::default(),
        request,
        s3: None,
    };
    (directory, analysis)
}

fn query(sql: &str) -> DataRequest {
    DataRequest::Query(DataArgs {
        sql: Some(sql.into()),
        ..Default::default()
    })
}

/// The rows, and the columns that hold values of several types.
async fn run(analysis: Analysis) -> Result<(Value, Vec<String>), DataError> {
    let run = move || execute(analysis, Arc::default(), &ScannedColumns::default());
    let mut done = tokio::task::spawn_blocking(run).await.unwrap()?;
    let result = done.result.result.expect("rows");
    let mixed = done.sources.remove(0).mixed_columns;
    Ok((json!(result.rows), mixed))
}

#[tokio::test]
async fn data_a_sqlite_value_is_the_same_value_in_a_statement() {
    let (_directory, analysis) = shop(
        "CREATE TABLE t (i INTEGER, n, b, day DATE, mixed);
         INSERT INTO t VALUES (9007199254740993, 1.5, x'00ff', '2026-12-26', 'a');
         INSERT INTO t VALUES (NULL, 2, NULL, NULL, 9007199254740993);
         INSERT INTO t VALUES (-1, NULL, x'', '', 1.0);
         INSERT INTO t VALUES (-2, 0, x'41', 'a' || char(0) || 'b', x'41ff');",
        query("SELECT i, n, octet_length(b), day, mixed, typeof(n) FROM shop.t"),
    )
    .await;
    assert_eq!(
        run(analysis).await.unwrap(),
        (
            json!([
                [
                    9_007_199_254_740_993_i64,
                    1.5,
                    2,
                    "2026-12-26",
                    "a",
                    "DOUBLE"
                ],
                [null, 2.0, null, null, "9007199254740993", "DOUBLE"],
                [-1, null, 0, "", "1.0", "DOUBLE"],
                [-2, 0.0, 1, "a\0b", "A\\xFF", "DOUBLE"],
            ]),
            vec!["t.mixed".to_owned()]
        )
    );
}

/// `broken` holds a text that is no text, which only a read of it finds.
#[tokio::test]
async fn data_a_sqlite_table_that_a_statement_does_not_name_is_not_read() {
    const BROKEN: &str = "CREATE TABLE broken (note TEXT); CREATE TABLE t (id); \
                          INSERT INTO broken VALUES (CAST(x'ff' AS TEXT)); INSERT INTO t VALUES (1)";
    for request in [
        query("SELECT id FROM shop.t"),
        query("WITH broken AS (SELECT * FROM Shop.T) SELECT id FROM broken"),
        DataRequest::Preview(DataArgs {
            table: Some("shop.t".into()),
            ..Default::default()
        }),
    ] {
        let (_directory, analysis) = shop(BROKEN, request).await;
        assert_eq!(run(analysis).await.unwrap().0, json!([[1]]));
    }
    let named = query("SELECT id FROM shop.t WHERE id IN (SELECT 1 FROM shop.broken)");
    let (_directory, analysis) = shop(BROKEN, named).await;
    let error = run(analysis).await.unwrap_err();
    let DataError::Sqlite {
        source_name,
        source,
    } = &error
    else {
        panic!("{error}");
    };
    assert_eq!(source_name, "shop");
    assert_eq!(
        source.to_string(),
        "column note holds a TEXT value kurama could not read"
    );
}

/// The plan and the columns need no row.
#[tokio::test]
async fn data_an_unknown_column_is_answered_with_the_tables_as_a_statement_names_them() {
    let (_directory, analysis) = shop(
        "CREATE TABLE a (id); CREATE TABLE b (note)",
        query("SELECT nte FROM shop.a, shop.b"),
    )
    .await;
    let error = run(analysis).await.unwrap_err().to_string();
    assert!(
        error.contains(
            r#"the tables read have "shop"."a"."id", "shop"."b"."note"; did you mean "note"?"#
        ),
        "{error}"
    );
}

#[tokio::test]
async fn data_a_sqlite_table_is_copied_with_its_rows_only_for_a_scan() {
    const TABLE: &str = "CREATE TABLE t (note TEXT); INSERT INTO t VALUES (CAST(x'ff' AS TEXT))";
    let explain = DataRequest::Query(DataArgs {
        sql: Some("SELECT * FROM shop.t".into()),
        explain: true,
        ..Default::default()
    });
    for request in [explain, DataRequest::Describe(DataArgs::default())] {
        let (_directory, analysis) = shop(TABLE, request).await;
        run(analysis).await.unwrap();
    }
}

#[tokio::test]
async fn data_the_engine_may_not_open_a_sqlite_file_itself() {
    let settings = "SELECT current_setting('allowed_paths')::VARCHAR, \
                    current_setting('enable_external_access'), count(*) FROM shop.t";
    let (_directory, analysis) = shop("CREATE TABLE t (id)", query(settings)).await;
    assert_eq!(run(analysis).await.unwrap().0, json!([["[]", false, 0]]));
}

/// A copy can take long, and the engine that is told to stop is not at work in it.
#[tokio::test]
async fn data_a_stopped_analysis_ends_the_read_of_a_sqlite_file() {
    let (_directory, analysis) = shop(
        "CREATE TABLE t AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n LIMIT 99999) SELECT i FROM n",
        query("SELECT * FROM shop.t"),
    )
    .await;
    let stopped = tokio::task::spawn_blocking(move || {
        let (mut sources, mut files) = (analysis.sources, analysis.files);
        let cancel = Arc::<Cancellation>::default();
        let connection = Connection::open(&[], cancel.clone()).unwrap();
        let mut open = open_all(&mut sources, &mut files, 1, &cancel).unwrap();
        cancel.cancel();
        let (file, tables) = (open.remove("shop").unwrap(), sources[0].table_names());
        file.copy(&connection, &tables, &mut sources[0], true)
    });
    let error = stopped.await.unwrap().unwrap_err();
    assert!(matches!(error, DataError::Sqlite { .. }), "{error}");
}

/// Without a lock a writer can change the file under the read. With one it cannot, and
/// what it writes afterwards is no reason to throw the result away.
#[tokio::test]
async fn data_a_sqlite_file_has_to_stay_the_same_only_where_nothing_locks_it() {
    for (statements, is_discarded) in [
        ("PRAGMA journal_mode = WAL; CREATE TABLE t (id)", true),
        ("CREATE TABLE t (id)", false),
    ] {
        let (_directory, mut analysis) = shop(statements, query("SELECT * FROM shop.t")).await;
        analysis.files[0].size += 1;
        let done = run(analysis).await;
        assert_eq!(matches!(done, Err(DataError::Changed)), is_discarded);
        assert_eq!(done.is_ok(), !is_discarded);
    }
}
