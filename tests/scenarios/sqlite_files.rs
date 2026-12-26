//! Runtime verification scenarios of `kurama data` over SQLite files that no
//! fixture can be: one that is locked, one that a writer left in the middle of a
//! change, and tables of values that do not fit their columns.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario writes.

use crate::support::{JsonExpect, Sandbox, Scenario};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{ConnectOptions, Connection};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A directory of SQLite files.
struct Files {
    directory: PathBuf,
    runtime: tokio::runtime::Runtime,
    _temporary: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        Self {
            // As the messages have it.
            directory: temporary.path().canonicalize().unwrap(),
            runtime: tokio::runtime::Runtime::new().unwrap(),
            _temporary: temporary,
        }
    }

    /// The path of the file `name`, and a connection to it that has run `statements`.
    fn write(&self, name: &str, statements: &'static str) -> (String, SqliteConnection) {
        let path = self.directory.join(name);
        let file = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let writer = self.runtime.block_on(async {
            let mut writer = file.connect().await.unwrap();
            let run = sqlx::raw_sql(statements).execute(&mut writer).await;
            run.unwrap();
            writer
        });
        (path.into_os_string().into_string().unwrap(), writer)
    }

    fn close(&self, (path, writer): (String, SqliteConnection)) -> String {
        self.runtime.block_on(writer.close()).unwrap();
        path
    }

    /// A copy of a file whose writer is in the middle of a change, as a crash leaves it.
    fn stopped(&self) -> String {
        let (path, _writer) = self.write(
            "whole.db",
            "PRAGMA cache_size = 1; CREATE TABLE t (id, note);
             INSERT INTO t WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n LIMIT 5000) SELECT i, 'note' FROM n;
             BEGIN; UPDATE t SET note = 'changed'",
        );
        let stopped = path.replace("whole.db", "stopped.db");
        for suffix in ["", "-journal"] {
            std::fs::copy(format!("{path}{suffix}"), format!("{stopped}{suffix}")).unwrap();
        }
        stopped
    }
}

/// Each failure says which file it is about and what to do next.
#[test]
fn data_a_sqlite_file_that_is_not_read_says_what_to_do() {
    let scenario = Scenario::new(
        "data_a_sqlite_file_that_is_not_read_says_what_to_do",
        "local-analytics",
        &[],
    );
    let mut sandbox = Sandbox::create(&scenario);
    let files = Files::new();
    let (locked, _writer) = files.write("locked.db", "CREATE TABLE t (id); BEGIN EXCLUSIVE");
    let legacy = files.close(files.write(
        "the legacy.db",
        "CREATE TABLE t (id, note TEXT); INSERT INTO t VALUES (1, CAST(x'ff' AS TEXT))",
    ));
    let stopped = files.stopped();
    let [locked, legacy, stopped] = [&locked, &legacy, &stopped].map(String::as_str);

    let started = Instant::now();
    let mut runs = vec![
        sandbox.run_cli(&["data", locked, "--tables", "--timeout", "1"]),
        sandbox.run_cli(&["data", locked, "--tables"]),
    ];
    let waited = started.elapsed();
    let ids = "SELECT id FROM t";
    for args in [
        &["data", legacy, "--query", "SELECT id FROM \"the legacy\".t"][..],
        &[
            "data",
            legacy,
            "--query",
            "SELECT id FROM \"the legacy\".t",
            "--json",
        ],
        &["db", legacy, "--query", ids],
        &["data", stopped, "--tables"],
        &["db", stopped, "--query", ids],
    ] {
        runs.push(sandbox.run_cli(args));
    }
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    for (run, key) in [(0, "locked, one second"), (1, "locked")] {
        v.keyed_run(run, key, |v| {
            v.expect_error("DATA_FAILED", 1)
                .expect_stderr_contains(
                    "the SQLite file locked was not read: the database file stayed locked",
                )
                .expect_stderr_contains("hint: another process is writing to the file; try again")
        });
    }
    v.check(
        "a locked file is waited for about a second",
        waited < Duration::from_secs(5),
        format!("{waited:?} for both"),
    );
    let equals = |text: &str| JsonExpect::Equals(text.into());
    let hint = format!("`kurama db '{legacy}' --query SQL` reads the table without that column");
    v.keyed_run(2, "a text that is none", |v| {
        v.expect_error("DATA_FAILED", 1)
            .expect_stderr_contains("column note holds a TEXT value kurama could not read")
            .expect_stderr_contains(&format!("hint: {hint}"))
    });
    v.keyed_run(3, "a text that is none, as JSON", |v| {
        v.expect_json_error("DATA_FAILED", 1)
            .expect_json_at("stderr", "/error/hint", &equals(&hint))
            .expect_json_at("stderr", "/error/next_actions/0/message", &equals(&hint))
    });
    v.keyed_run(4, "without the column", |v| {
        v.expect_exit_code(0).expect_stdout_equals("id\n1\n")
    });
    for (run, key, code) in [
        (5, "stopped, data", "DATA_FAILED"),
        (6, "stopped, db", "DB_FAILED"),
    ] {
        v.keyed_run(run, key, |v| {
            v.expect_error(code, 1)
                .expect_stderr_contains("a program stopped in the middle of a change to the file")
                .expect_stderr_contains(
                    "hint: open the file once with a program that may write to it",
                )
        });
    }
    v.expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// SQLite types values and not columns. A statement that fails for it says which
/// columns are text, and a preview reads no more than it shows.
#[test]
fn data_a_sqlite_table_of_loose_types_is_read_and_explained() {
    let scenario = Scenario::new(
        "data_a_sqlite_table_of_loose_types_is_read_and_explained",
        "local-analytics",
        &[],
    );
    let mut sandbox = Sandbox::create(&scenario);
    let files = Files::new();
    let shop = files.close(files.write(
        "shop.db",
        "CREATE TABLE orders (id INTEGER, amount); INSERT INTO orders VALUES (1, 42), (2, 1.5), (3, 'none');
         CREATE TABLE unnamed (id INTEGER, \"\" TEXT); INSERT INTO unnamed VALUES (1, 'x');
         CREATE TABLE late (id INTEGER); INSERT INTO late VALUES (1), (2), (3), ('text')",
    ));
    let shop = shop.as_str();
    let events = files.directory.join("events.csv");
    let broken_after_the_sample = format!("id,n\n{}1,none\n", "1,1\n".repeat(60_000));
    std::fs::write(&events, broken_after_the_sample).unwrap();
    let events = events.to_str().unwrap();
    let runs = [
        &[
            "data",
            shop,
            "--query",
            "SELECT sum(amount) FROM shop.orders",
        ][..],
        &[
            "data",
            shop,
            "--query",
            "SELECT CAST(amount AS DOUBLE) FROM shop.orders",
        ],
        &["data", shop, "--query", "SELECT nosuch FROM shop.orders"],
        &["data", shop, "--query", "SELECT * FROM shop.unnamed"],
        &[
            "data",
            shop,
            "--query",
            "SELECT id FROM shop.orders",
            "--explain",
            "--jq",
            ".rows[][1]",
        ],
        &[
            "data",
            shop,
            "--preview",
            "shop.late",
            "--max-rows",
            "2",
            "--json",
        ],
        &["data", shop, "--preview", "shop.late", "--json"],
        // DuckDB reports a broken row of a CSV as it does a failed cast.
        &[
            "data",
            shop,
            events,
            "--query",
            "SELECT sum(n), sum(TRY_CAST(amount AS DOUBLE)) FROM events JOIN shop.orders USING (id)",
        ],
        &["data", shop, "--query", "SELECT cout(*) FROM shop.orders"],
        &[
            "data",
            shop,
            "--preview",
            "shop.unnamed",
            "--max-rows",
            "9223372036854775807",
        ],
    ]
    .map(|args| sandbox.run_cli(args))
    .to_vec();
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    let equals = |value: serde_json::Value| JsonExpect::Equals(value);
    let names = "; the columns with values of several types are read as text: \"shop\".\"orders\".\"amount\"; TRY_CAST makes one a number";
    for (run, key) in [(0, "refused"), (1, "failed")] {
        v.keyed_run(run, key, |v| {
            v.expect_error("DATA_INVALID", 2)
                .expect_stderr_contains(names)
        });
    }
    v.keyed_run(2, "another cause", |v| {
        v.expect_error("DATA_INVALID", 2)
            .expect_stderr_contains("no column \"nosuch\" here")
            .expect_stderr_excludes("of several types")
    });
    v.keyed_run(3, "a column without a name", |v| {
        v.expect_exit_code(0)
            .expect_stdout_equals("id\tcolumn1\n1\tx\n")
    });
    v.keyed_run(4, "the plan of what is there", |v| {
        v.expect_exit_code(0).expect_stdout_contains("~3 rows")
    });
    v.keyed_run(5, "a preview of whole numbers", |v| {
        v.expect_exit_code(0)
            .expect_json_at("stdout", "/rows", &equals(serde_json::json!([[1], [2]])))
            .expect_json_at("stdout", "/truncated", &equals(true.into()))
            .expect_json_at("stdout", "/columns/0/data_type", &equals("Int64".into()))
    });
    v.keyed_run(6, "a preview with a text", |v| {
        v.expect_exit_code(0)
            .expect_json_at("stdout", "/truncated", &equals(false.into()))
            .expect_json_at("stdout", "/columns/0/data_type", &equals("Utf8".into()))
    });
    v.keyed_run(7, "a broken row of the CSV", |v| {
        v.expect_error("DATA_FAILED", 1)
            .expect_stderr_contains("check the input format")
            .expect_stderr_excludes("of several types")
    });
    v.keyed_run(8, "a misspelled function", |v| {
        v.expect_error("DATA_INVALID", 2)
            .expect_stderr_contains("check syntax and column names")
            .expect_stderr_excludes("of several types")
    });
    v.keyed_run(9, "the greatest limit", |v| {
        v.expect_exit_code(0)
            .expect_stdout_equals("id\tcolumn1\n1\tx\n")
    });
    v.expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
