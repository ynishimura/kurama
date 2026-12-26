//! Runtime verification scenarios of the `local-analytics` feature.
//! `tests/scenarios/main.rs` holds the naming rule and what each
//! scenario writes.

use crate::support;
use crate::support::Scenario;
use crate::support::tui::{self, Key};
use rustix::process::Signal;

/// Ctrl-C stops the statement and reports it; SIGTERM ends the run. Neither
/// leaves the partial export or the engine's own directory.
#[test]
fn data_signals_stop_the_worker_and_remove_the_export() {
    let id = "data_signals_stop_the_worker_and_remove_the_export";
    for signal in [Signal::INT, Signal::TERM] {
        let scenario = support::Scenario::new(id, "local-analytics", &[]);
        let mut sandbox = support::Sandbox::create(&scenario);
        let directory = sandbox.home.join("interrupted-export");
        std::fs::create_dir(&directory).unwrap();
        let export = directory.join("result.csv");
        let args = [
            "data",
            "--from",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/data/orders.csv"
            ),
            "--query",
            "SELECT sum(a.i*b.i) FROM range(100000000) a(i), range(100000000) b(i)",
            "--export",
            export.to_str().unwrap(),
        ];
        // The worker has made its temporary export.
        let reached =
            |_: &support::Sandbox| std::fs::read_dir(&directory).unwrap().next().is_some();
        let run = sandbox.run_cli_signalled(&args, signal, reached, |_| ());
        let mut v = sandbox.finish(scenario.id, scenario.feature, vec![run], vec![]);
        if signal == Signal::INT {
            v.expect_error("DATA_FAILED", 1)
                .expect_stderr_contains("interrupted");
        } else {
            v.expect_exit_code(143).expect_stderr_excludes("error[");
        }
        v.expect_sts_actions(&[])
            .expect_op_calls(0)
            .expect_no_files_written();
        v.finish();
    }
}

/// The answer of an export is filtered before its file is kept: Ctrl-C waits for
/// the filter, 5 s at most, and leaves no file with the rows.
#[test]
fn data_ctrl_c_beside_a_filter_leaves_no_file_of_an_export() {
    let id = "data_ctrl_c_beside_a_filter_leaves_no_file_of_an_export";
    let scenario = support::Scenario::new(id, "local-analytics", &[]);
    let mut sandbox = support::Sandbox::create(&scenario);
    let directory = sandbox.home.join("interrupted-export");
    std::fs::create_dir(&directory).unwrap();
    let export = directory.join("result.csv");
    let run = sandbox.run_cli_interrupted_beside_a_program(&[
        "data",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/data/orders.csv"
        ),
        "--query",
        "SELECT * FROM data",
        "--export",
        export.to_str().unwrap(),
        "--jq",
        "[repeat(1)]",
    ]);
    let mut v = sandbox.finish(scenario.id, scenario.feature, vec![run], vec![]);
    v.expect_json_error("JQ_ERROR", 1)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn data_tty_reports_elapsed_seconds_while_the_engine_runs() {
    let id = "data_tty_reports_elapsed_seconds_while_the_engine_runs";
    let mut t = tui::launch_command(
        Scenario::tui(id).for_feature("local-analytics"),
        tui::STANDARD,
        &[
            "data",
            "--from",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/data/orders.csv"
            ),
            "--query",
            "SELECT sum(a.i*b.i) FROM range(100000000) a(i), range(100000000) b(i)",
            "--timeout",
            "3",
        ],
    );
    // A person watching a long scan sees it is alive, and only the seconds.
    t.wait_for("# scanning 1s");
    let screen = t.screen_text();
    // The second run has no pseudo terminal. It is slow the same way, so a
    // ticker that ignored the terminal check would be seen here.
    let mut v = t.exit_then_run(&[&[
        "data",
        "--from",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/data/orders.csv"
        ),
        "--query",
        "SELECT sum(a.i*b.i) FROM range(100000000) a(i), range(100000000) b(i)",
        "--timeout",
        "2",
    ]]);
    v.check(
        "the elapsed line carries no percentage, estimate or byte count",
        screen.lines().any(|line| line.trim() == "# scanning 1s"),
        screen,
    );
    // A PTY merges both streams; a failed run's terminal text is recorded as
    // its stderr.
    let terminal = v.observed.runs[0].stderr.clone();
    v.check(
        "the progress line ends before the error, which stays one line",
        v.observed.runs[0].exit_code == Some(1)
            && terminal.contains("# scanning")
            && terminal
                .lines()
                .any(|line| line.trim_end().starts_with("error[DATA_FAILED]")),
        terminal,
    );
    let piped = v.observed.runs[1].clone();
    v.check(
        "without a terminal the same wait prints no progress and no carriage return",
        piped.exit_code == Some(1)
            && piped.stdout.is_empty()
            && piped.stderr.starts_with("error[DATA_FAILED]")
            && !piped.stderr.contains('#')
            && !piped.stderr.contains('\r'),
        format!("{}|{}", piped.stdout, piped.stderr),
    );
    v.finish();
}

/// A workspace of two sources.
pub(super) const LAKE_CONFIG: &str = concat!(
    "[data.lake]\nroot_dir = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/data\"\n",
    "[[data.lake.sources]]\nname = \"orders\"\npath = \"orders.parquet\"\n",
    "[[data.lake.sources]]\nname = \"events\"\npath = \"events.jsonl\"\n",
);

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_opens_a_found_file_on_its_rows() {
    // From the home screen without a configuration: Enter on a CSV file shows
    // its rows, SQL runs over it, and q comes back to its row. `c` copies the
    // command that prints what is shown.
    let id = "tui_data_opens_a_found_file_on_its_rows";
    let mut t = tui::launch(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_fake_tools()
            .with_files_here()
            .without_aws_files()
            .with_config("[onepassword]\nenabled = false\n"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .key(Key::Char('5'))
        .wait_for("Data (2)")
        .expect_row_with(&["▸", "data", "orders.csv", "found here"])
        .key(Key::Enter)
        .wait_for("[Preview]")
        .expect_text("鞍馬 kurama data")
        .expect_text("./orders.csv  duckdb")
        .expect_text("READ ONLY")
        .expect_row_with(&["id", "total"])
        .expect_row_with(&["1", "20"])
        .expect_text("1 row")
        .snapshot("rows");
    let screen = t.screen_text();
    let after_engine = screen
        .lines()
        .next()
        .and_then(|line| line.split_once("duckdb"));
    t.check(
        "the header names the file once",
        after_engine.is_some_and(|(_, rest)| rest.split_whitespace().skip(1).eq(["READ", "ONLY"])),
        screen,
    );
    t.key(Key::Char('c'))
        .wait_for("copied to the clipboard")
        .key(Key::Char('s'))
        .wait_for("[SQL]")
        .expect_text("SELECT * FROM data LIMIT 10")
        .snapshot("sql-empty")
        .type_text("SELECT total * 2 AS twice FROM data")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["twice"])
        .expect_row_with(&["40"])
        .snapshot("result")
        .key(Key::Char('c'))
        .wait_for("copied to the clipboard")
        .key(Key::Char('q'))
        .wait_for("Data (2)")
        .expect_row_with(&["▸", "data", "orders.csv", "found here"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    let copied = v.observed.runs[0].clipboard_calls.clone();
    v.check(
        "c copied the command of the preview, then the one of the statement",
        copied
            == [
                "kurama data ./orders.csv --preview data",
                "kurama data ./orders.csv --query 'SELECT total * 2 AS twice FROM data'",
            ],
        format!("{copied:?}"),
    );
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_browses_a_workspace_and_finds_a_column() {
    let id = "tui_data_browses_a_workspace_and_finds_a_column";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_extra_config(LAKE_CONFIG),
        tui::STANDARD,
        &["data", "lake"],
    );
    t.wait_for("Tables (2)")
        .expect_text("lake  duckdb")
        .expect_text("2 sources")
        .expect_row_with(&["▸", "orders (parquet)"])
        .expect_row_with(&["events (jsonl)"])
        .snapshot("opened")
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("column_type")
        .expect_row_with(&["column_name", "column_type"])
        .expect_row_with(&["identifier"])
        .key(Key::Char('/'))
        .type_text("wrong")
        .wait_for("/wrong_")
        .key(Key::Ctrl('u'))
        .type_text("ident")
        .wait_for("/ident_  1 column matches")
        .expect_row_with(&["▸ identifier"])
        .snapshot("found-column")
        .key(Key::Enter)
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_text("3 rows")
        // Read as an integer, not a float; the column shows its beginning.
        .expect_row_with(&["▸", "購入", "9007199254…"])
        .key(Key::Char('/'))
        .type_text("event")
        .wait_for("/event_  1 column matches")
        .key(Key::Enter)
        .key(Key::Enter)
        .wait_for("┏ Cell ")
        .expect_text("column    event")
        .snapshot("cell")
        .key(Key::Esc)
        .resize(tui::SMALL)
        .expect_footer_contains("cell")
        .expect_footer_contains("? help")
        .snapshot("compact");
    t.key(Key::Char('q'));
    let mut v = t.exit_then_run(&[&["data", "lake"]]);
    // The last run is the CLI without a terminal; the first the screen.
    v.keyed_run(0, "the screen quits cleanly", |v| v.expect_exit_code(0))
        .expect_error("DATA_INVALID", 2)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// The tables of a SQLite file are listed under the name of the file, open as any
/// other, and join the CSV on the SQL tab.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_joins_a_csv_with_a_sqlite_file() {
    let id = "tui_data_joins_a_csv_with_a_sqlite_file";
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");
    let mut t = tui::launch_command(
        Scenario::tui(id).for_feature("local-analytics"),
        tui::STANDARD,
        &[
            "data",
            &format!("{fixtures}data/customers.csv"),
            &format!("{fixtures}db/app.sqlite3"),
            "--explore",
        ],
    );
    t.wait_for("Tables (4)")
        .expect_row_with(&["▸", "customers (csv)"])
        .key(Key::Down)
        .expect_row_with(&["▸", "app.customers (sqlite)"])
        .key(Key::Enter)
        .wait_for("column_type")
        .expect_row_with(&["name", "VARCHAR"])
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_row_with(&["2", "日本語"])
        .snapshot("preview")
        .key(Key::Char('s'))
        .expect_text("SELECT * FROM \"app\".\"customers\" LIMIT 10")
        .type_text("SELECT name FROM customers c JOIN app.customers a ON a.id = c.customer_id")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["日本語"])
        .snapshot("joined");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// A file whose first line does not fit is short of it on every tab, which the
/// line under the rows says; a file that fits has nothing there.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_says_what_is_missing_from_a_csv() {
    let id = "tui_data_says_what_is_missing_from_a_csv";
    let config = LAKE_CONFIG
        .replace("events.jsonl", "titled.csv")
        .replace("orders.parquet", "commented.csv");
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_extra_config(&config),
        tui::STANDARD,
        &["data", "lake"],
    );
    let missing = "1 leading line of events not read; set header to refuse it";
    t.wait_for("Tables (2)")
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("column_type")
        .expect_text(missing)
        .expect_row_with(&["amount", "BIGINT"])
        .snapshot("columns")
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_text(missing)
        .key(Key::Char('s'))
        .type_text("SELECT sum(amount) AS total FROM events")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["50"])
        .expect_text(missing)
        .key(Key::Char('s'))
        .key(Key::Ctrl('u'))
        .type_text("SELECT count(*) AS colors FROM orders")
        .key(Key::Enter)
        .wait_for("begins a comment in orders")
        .expect_text("rows can be missing and values cut; set comment to")
        .expect_no_text("events not read")
        .key(Key::Char('s'))
        .key(Key::Ctrl('u'))
        .type_text("SELECT 1 AS one")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_text("1 row")
        .expect_no_text("not read")
        .expect_no_text("SYNTHETIC");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_esc_stops_a_scan_and_only_reads_run() {
    let id = "tui_data_esc_stops_a_scan_and_only_reads_run";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_extra_config(LAKE_CONFIG)
            .with_env("NO_COLOR", "1"),
        tui::STANDARD,
        &["data", "lake"],
    );
    t.wait_for("Tables (2)")
        .expect_default_colors()
        .expect_bold_text("READ ONLY")
        .key(Key::Char('s'))
        .type_text("SELECT sum(a.i*b.i) FROM range(100000000) a(i), range(100000000) b(i)")
        .key(Key::Enter)
        .wait_for("running the statement… 1 s")
        .expect_footer_contains("Esc stop")
        // Still a text field: `q` is a letter, not the key that quits.
        .type_text(" -- q")
        .wait_for("b(i) -- q")
        .key(Key::Esc)
        .wait_for("data operation was interrupted")
        .snapshot("stopped")
        .key(Key::Ctrl('u'))
        .type_text("COPY orders TO 'stolen.csv'")
        .key(Key::Enter)
        .wait_for("only one read-only SELECT runs here")
        .expect_text("COPY orders TO 'stolen.csv'")
        .snapshot("refused")
        .key(Key::Ctrl('u'))
        .type_text("SELECT count(*) AS n FROM orders")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_text("1 row");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// A statement that does not run stays as typed, says why under itself and
/// has the cursor where it is wrong: the correction is typed there.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_a_failed_statement_puts_the_cursor_on_the_error() {
    let id = "tui_data_a_failed_statement_puts_the_cursor_on_the_error";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_extra_config(LAKE_CONFIG),
        tui::STANDARD,
        &["data", "lake"],
    );
    t.wait_for("Tables (2)")
        .key(Key::Char('s'))
        .type_text("SELECT '注文' AS kind, amout FROM orders")
        .key(Key::Enter)
        .wait_for("no column \"amout\" here (line 1, column 22); the tables read have")
        .expect_text("SELECT '注文' AS kind, ▏amout FROM orders")
        .expect_text("\"note\"; did you mean \"amount\"?")
        .snapshot("failed");
    // `?` would be typed; the help leads back to the statement as it was.
    t.expect_footer_contains("F1 help")
        .key(Key::F1)
        .wait_for("┏ Help")
        .key(Key::Esc)
        .wait_for("SELECT '注文' AS kind, ▏amout FROM orders");
    for _ in 0..4 {
        t.key(Key::Right);
    }
    t.type_text("n")
        .wait_for("SELECT '注文' AS kind, amoun▏t FROM orders")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["kind", "amount"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// One role for the whole screen, taken before it opens, and the object read
/// with nothing else. The copied command names the profile, never its keys.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_reads_an_s3_object_with_one_role() {
    let id = "tui_data_reads_an_s3_object_with_one_role";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_fake_tools(),
        tui::STANDARD,
        &[
            "data",
            "s3://data-bucket/orders.parquet",
            "--aws-profile",
            "dev",
            "--explore",
        ],
    );
    t.wait_for("[Preview]")
        .expect_text("as dev")
        .expect_row_with(&["customer_id", "amount"])
        .snapshot("rows")
        .key(Key::Char('c'))
        .wait_for("copied to the clipboard")
        .key(Key::Esc)
        .key(Key::Enter)
        .wait_for("[Columns]")
        .expect_row_with(&["amount", "DECIMAL"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole"])
        .expect_op_calls(0)
        .expect_no_files_written();
    let copied = v.observed.runs[0].clipboard_calls.clone();
    v.check(
        "the copied command signs with the same profile",
        copied == ["kurama data s3://data-bucket/orders.parquet --aws-profile dev --preview data"],
        format!("{copied:?}"),
    );
    v.finish();
}

/// What is wrong with the inputs is the CLI's own error, before the screen.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_a_missing_file_exits_without_opening_the_screen() {
    let id = "tui_data_a_missing_file_exits_without_opening_the_screen";
    let mut t = tui::launch_command(
        Scenario::tui(id).for_feature("local-analytics"),
        tui::WIDE,
        &["data", "./nowhere.csv", "--explore"],
    );
    t.wait_for("error[DATA_INVALID]")
        .expect_no_text("Tables")
        .expect_text("matched no files");
    let mut v = t.exit_then_run(&[&["data", "./nowhere.csv", "--explore"]]);
    v.expect_error("DATA_INVALID", 2)
        .expect_stderr_contains("the data explorer needs a terminal")
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// Four regions, one below zero, over three days.
const SALES: &str = "day,region,total\n\
                     2024-03-01,東京,120.50\n\
                     2024-03-02,大阪,80.25\n\
                     2024-03-02,東京,130.25\n\
                     2024-03-03,refunds,-60.00\n\
                     2024-03-03,福岡,-70.00\n";

/// The file is taken away once the result is on screen, so a chart or a
/// summary that read it again would end in the error the last key shows.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_charts_a_grouped_result_without_a_request() {
    let id = "tui_charts_a_grouped_result_without_a_request";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("local-analytics")
            .with_env("NO_COLOR", "1")
            .with_home_file("sales.csv", SALES),
        tui::SMALL,
        &["data", "./sales.csv", "--explore", "--max-rows", "3"],
    );
    t.wait_for("[Preview]")
        .expect_footer_contains("v chart")
        .key(Key::Char('v'))
        .wait_for("total over day")
        .expect_text("Partial: only the first 3 rows were read; more rows exist.")
        .expect_row_with(&["▸ 2024-03-01  120.5"])
        .expect_row_with(&["130.25│", "•"])
        .expect_row_with(&["2024-03-01 ", " 2024-03-02 "])
        .snapshot("line")
        .key(Key::Char('s'))
        .type_text(
            "SELECT region, sum(total) AS total, encode(region) AS raw, to_days(12 - count(*)::INT) AS span FROM data GROUP BY region ORDER BY total DESC",
        )
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["▸ 東京", "250.75"])
        .remove_home_file("sales.csv")
        .key(Key::Char('v'))
        .wait_for("query  chart")
        .expect_text("Partial: only the first 3 rows were read; more rows exist.")
        .expect_row_with(&["region", "total"])
        .expect_row_with(&["▸ 東京", "250.75", "│██████"])
        .expect_row_with(&["  大阪", "80.25", "│███"])
        .expect_row_with(&["  refunds", "-60.0", "██│"])
        .expect_no_text("福岡")
        .expect_default_colors()
        .expect_bold_text("▸")
        .snapshot("bars")
        .key(Key::Down)
        .expect_row_with(&["▸ 大阪", "80.25"])
        .key(Key::Char('v'))
        .wait_for("query  summary")
        .expect_text("Partial: only the first 3 rows were read; more rows exist.")
        .expect_row_with(&["column", "type", "nulls", "distinct", "minimum", "maximum"])
        .expect_row_with(&["▸ region", "Utf8", "0", "3", "refunds", "東京"])
        .expect_row_with(&["  total", "Float64", "0", "3", "-60.0", "250.75"])
        .expect_row_with(&["  raw", "Binary", "0         3  -        -"])
        .expect_row_with(&["  span", "Interv…", "0         2  -        -"])
        .snapshot("summary")
        .resize(tui::WIDE)
        .expect_row_with(&["▸ region", "refunds", "東京"])
        .snapshot("summary-wide")
        .key(Key::Char('v'))
        .expect_no_text("summary")
        .expect_no_text("Partial")
        .expect_row_with(&["▸ 大阪", "80.25"])
        .key(Key::Char('p'))
        .wait_for("┏ Error ")
        .expect_text("matched no files")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
