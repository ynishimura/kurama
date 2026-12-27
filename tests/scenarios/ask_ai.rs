//! Runtime verification scenarios of a question to an AI in the explorers of
//! tables, files and an API: what is on the clipboard, and what a paste does.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use super::api_explorer::PETSTORE_FILE_CONFIG;
use crate::support::tui::{self, Key, Tui};
use crate::support::{Scenario, Verification};

pub(super) const APP_CONFIG: &str = concat!(
    "[db.app]\nengine = \"sqlite\"\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n"
);

pub(super) fn open_app(id: &'static str) -> Tui {
    let scenario = Scenario::tui(id)
        .for_feature("database")
        .with_extra_config(APP_CONFIG)
        .with_fake_tools();
    let mut t = tui::launch_command(scenario, tui::SMALL, &["db", "app"]);
    t.wait_for("Tables (3)").expect_footer_contains("a ask AI");
    t
}

/// What the run put on the clipboard has the parts, and nothing of `absent` or
/// of this machine.
pub(super) fn expect_copied(v: &mut Verification, parts: &[&str], absent: &[&str]) {
    let copied = v.observed.runs[0].clipboard_calls.join("\n");
    let missing: Vec<_> = parts
        .iter()
        .filter(|part| !copied.contains(**part))
        .collect();
    v.check(
        "the question has all the AI needs",
        missing.is_empty(),
        format!("without {missing:?}: {copied}"),
    );
    let of_this_machine = [
        env!("CARGO_MANIFEST_DIR"),
        "app.sqlite3",
        "db app",
        "127.0.0.1",
    ];
    let told: Vec<_> = absent
        .iter()
        .chain(&of_this_machine)
        .filter(|part| copied.contains(**part))
        .collect();
    v.check(
        "and no value and no place",
        told.is_empty(),
        format!("with {told:?}: {copied}"),
    );
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
}

/// The question is of any length and language, and the answer is taken as it was
/// copied, with its sentences.
#[test]
fn tui_db_a_question_is_copied_with_the_tables_and_the_answer_runs() {
    let mut t = open_app("tui_db_a_question_is_copied_with_the_tables_and_the_answer_runs");
    let question = "ステータスごとの注文の件数を、件数の多い順に知りたい。顧客の名前も一緒に並べて、注文が1件もない顧客も0件として出してほしい";
    t.key(Key::Char('a'))
        .wait_for("with 3 tables, 12 columns, no rows")
        .type_text(question)
        .wait_for("出してほしい▏")
        .expect_footer_contains("Enter copy")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("Copied with 3 tables, 12 columns, no rows.")
        .expect_footer_contains("paste the answer")
        .snapshot("copied")
        .paste_text(
            "Here is the statement:\n\n```sql\n-- per customer\nSELECT c.name, o.status, count(o.id) AS n\n\
             FROM customers c\nLEFT JOIN orders o ON o.customer_id = c.id\n\
             GROUP BY 1, 2\nORDER BY n DESC\n```\n\nIt counts the orders; `n` is 0 without one.",
        )
        .wait_for("[SQL]")
        .expect_row_with(&["┃ ▏-- per customer"])
        .expect_row_with(&["┃ ORDER BY n DESC"])
        .expect_text("Enter runs it")
        .expect_no_text("```")
        .snapshot("answer")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["ACME", "open", "2"])
        .snapshot("result");
    let mut v = t.quit();
    expect_copied(
        &mut v,
        &[
            &format!("The question: {question}\n"),
            "The SQL is that of SQLite 3.",
            "at most 1000 rows",
            "\ncustomers(id INTEGER primary key, name TEXT)\n",
            "customer_id INTEGER references customers.id",
            "\nopen_orders(",
        ],
        &["ACME", "日本語", "not a number", "9223372036854775807"],
    );
    v.finish();
}

/// `a` and Enter on the error, without a word.
#[test]
fn tui_db_a_failed_statement_is_asked_again_with_its_error() {
    let mut t = open_app("tui_db_a_failed_statement_is_asked_again_with_its_error");
    t.paste_text("SELECT state, count(*) FROM orders WHERE note <> 'private' GROUP BY state")
        .wait_for("[SQL]")
        .key(Key::Enter)
        .wait_for("no such column: state")
        .expect_footer_contains("a ask AI to correct it")
        .snapshot("refused")
        .key(Key::Char('a'))
        .wait_for("Enter copies it with the failed statement, its error,")
        .expect_text("Enter alone asks for the correction")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("Copied with the failed statement, its error, 3 tables")
        .paste_text("```\nSELECT status, count(*) FROM orders GROUP BY status;\n```")
        .wait_for("▏SELECT status, count(*)")
        .expect_footer_contains("^Z last one")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["void", "1"]);
    let mut v = t.quit();
    expect_copied(
        &mut v,
        &[
            "This statement failed; correct it:\n\n```sql\nSELECT state, count(*) FROM orders",
            "The error: ",
            "no such column: state",
        ],
        &["The question", "ACME"],
    );
    v.finish();
}

/// On a result the paste is an answer too; it waits for Enter, and `Ctrl-Z`
/// swaps it with the statement that was there. Without a code block it goes
/// into the statement that is being typed.
#[test]
fn tui_db_a_paste_replaces_the_statement_and_comes_back() {
    let id = "tui_db_a_paste_replaces_the_statement_and_comes_back";
    let scenario = Scenario::tui(id)
        .for_feature("database")
        .with_extra_config(APP_CONFIG)
        .with_env("NO_COLOR", "1");
    let mut t = tui::launch_command(scenario, tui::SMALL, &["db", "app"]);
    t.wait_for("Tables (3)")
        .key(Key::Char('s'))
        .wait_for("[SQL]")
        .type_text("SELECT 40 + 2 AS first")
        .key(Key::Enter)
        .wait_for("[Result]")
        .paste_text("Try this:\n~~~sql\nSELECT 'other' AS second;\n~~~\nIt has one row.")
        .wait_for("▏SELECT 'other' AS second")
        .expect_no_text("SELECT 40")
        .expect_default_colors()
        .snapshot("replaced")
        .key(Key::Char('\t'))
        .wait_for("[Result]")
        .expect_row_with(&["▸ 42"])
        .key(Key::Char('s'))
        .key(Key::Ctrl('g'))
        .wait_for("┏ Ask an AI")
        .key(Key::Esc)
        .key(Key::Ctrl('z'))
        .wait_for("SELECT 40 + 2 AS first▏")
        .key(Key::Ctrl('z'))
        .wait_for("SELECT 'other' AS second▏")
        .type_text(", 7 ")
        .paste_text("AS\nthird")
        .wait_for("third▏")
        .expect_row_with(&["┃ SELECT 'other' AS second, 7 AS"])
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["other", "7"])
        // The next answer is one, although the cursor is behind the last one.
        .key(Key::Char('s'))
        .wait_for("third▏")
        .paste_text("SELECT 8 AS fourth")
        .wait_for("▏SELECT 8 AS fourth")
        .expect_no_text("second")
        .key(Key::Enter)
        .wait_for("fourth")
        .expect_row_with(&["▸ 8"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// It is looked at before Enter, so it begins with its first line, and the rest
/// is a few keys away. A question of the AI itself changes nothing.
#[test]
fn tui_db_a_long_answer_is_read_from_its_first_line() {
    let mut t = open_app("tui_db_a_long_answer_is_read_from_its_first_line");
    let columns: Vec<_> = (1..=30).map(|n| format!("  {n} AS c{n}")).collect();
    let sql = format!(
        "-- of each order\nSELECT id,\n{}\nFROM orders",
        columns.join(",\n")
    );
    t.paste_text(&format!("Here it is: ```sql\n{sql}```\nIt has 31 columns."))
        .wait_for("┃ ▏-- of each order")
        .expect_row_with(&["┃ ↓ 16 lines below"])
        .paste_text("Which of the orders do you mean?")
        .wait_for("no statement in that paste; nothing is changed")
        .expect_row_with(&["┃ ▏-- of each order"]);
    for _ in 0..20 {
        t.key(Key::Down);
    }
    t.wait_for("┃ ▏  19 AS c19,")
        .expect_row_with(&["┃ ↑ 5 lines above"])
        .expect_row_with(&["┃ ↓ 12 lines below"])
        .snapshot("middle")
        .key(Key::End)
        .wait_for("┃ FROM orders▏")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["id", "c1", "c2"]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    v.finish();
}

/// `CAST` of a value that is no number, and a file that another program takes
/// away meanwhile: the question goes without its columns.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_a_failed_cast_is_asked_again_beside_a_file_that_is_gone() {
    let id = "tui_data_a_failed_cast_is_asked_again_beside_a_file_that_is_gone";
    let customers = "customer,region\n1,West\n";
    let scenario = Scenario::tui(id)
        .for_feature("local-analytics")
        .with_fake_tools()
        .with_home_file("orders.csv", "id,customer,amount\n1,1,20\n2,1,oops\n")
        .with_home_file("customers.csv", customers);
    let files = ["data", "customers.csv", "orders.csv", "--explore"];
    let mut t = tui::launch_command(scenario, tui::SMALL, &files);
    t.wait_for("Tables (2)")
        .paste_text("SELECT sum(CAST(amount AS DOUBLE)) AS total FROM orders")
        .wait_for("[SQL]")
        .key(Key::Enter)
        .wait_for("DATA_FAILED")
        .expect_footer_contains("a ask AI to correct it")
        .remove_home_file("customers.csv")
        .key(Key::Char('a'))
        .wait_for("Without the columns of customers: ")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("Copied with the failed statement, its error, 1 table,")
        .expect_text("3 columns, 1 more by name, no rows.")
        .snapshot("copied")
        .write_home_file("customers.csv", customers)
        .paste_text("```sql\nSELECT sum(TRY_CAST(amount AS DOUBLE)) AS total FROM orders\n```")
        .wait_for("▏SELECT sum(TRY_CAST")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["▸ 20"]);
    let mut v = t.quit();
    expect_copied(
        &mut v,
        &[
            "```sql\nSELECT sum(CAST(amount AS DOUBLE)) AS total FROM orders\n```",
            "TRY_CAST gives NULL",
            "\norders(id BIGINT, customer BIGINT, amount VARCHAR)\n",
            "customers",
        ],
        &["oops", "West", "customers.csv"],
    );
    v.finish();
}

/// The names that the engine of files wants, and the column that it reads as
/// text.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_data_a_question_names_the_tables_as_the_engine_reads_them() {
    let id = "tui_data_a_question_names_the_tables_as_the_engine_reads_them";
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/");
    let scenario = Scenario::tui(id)
        .for_feature("local-analytics")
        .with_fake_tools();
    let csv = format!("{fixtures}data/customers.csv");
    let app = format!("{fixtures}db/app.sqlite3");
    let mut t = tui::launch_command(scenario, tui::SMALL, &["data", &csv, &app, "--explore"]);
    t.wait_for("Tables (4)")
        .key(Key::Char('a'))
        .wait_for("with 4 tables, 14 columns, no rows")
        .type_text("the region of each order")
        .key(Key::Enter)
        .wait_for("Copied with 4 tables")
        .paste_text(
            "```sql\nSELECT o.id, c.region\nFROM app.orders o\n\
             JOIN customers c ON CAST(c.customer_id AS INTEGER) = o.customer_id\nORDER BY o.id\n```",
        )
        .wait_for("▏SELECT o.id, c.region")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["2", "West"]);
    let mut v = t.quit();
    expect_copied(
        &mut v,
        &[
            "The SQL is that of DuckDB 2.",
            "\ncustomers(customer_id VARCHAR, region VARCHAR)\n",
            "\napp.customers(id BIGINT, name VARCHAR)\n",
            "amount VARCHAR mixed",
            "TRY_CAST",
        ],
        &["East", "ACME", "not a number"],
    );
    v.finish();
}

/// A filter of several lines, each with a comment that ends with its line.
#[test]
fn tui_explorer_a_question_about_a_response_becomes_a_filter() {
    let scenario = Scenario::tui("tui_explorer_a_question_about_a_response_becomes_a_filter")
        .for_feature("api-explorer")
        .with_fake_tools()
        .with_extra_config(PETSTORE_FILE_CONFIG);
    let mut t = tui::launch_command(scenario, tui::SMALL, &["api", "pets"]);
    t.wait_for("Operations (5)")
        .key(Key::Down)
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("┏ pets/get  GET /pets/{petId} ")
        .type_text("p1")
        .key(Key::Enter)
        .wait_for("HTTP 200 OK")
        .expect_footer_contains("a ask AI")
        .key(Key::Char('a'))
        .wait_for("the names of fields and")
        .type_text("who, and where?")
        .snapshot("question")
        .key(Key::Enter)
        .wait_for("Copied with ")
        .paste_text(
            "This filter does it:\n\n```jq\n# who # and where\n[.login, # the name\n  .path] # the path\n\
             | join(\" at \")\n```\n\nIt gives one line.",
        )
        .wait_for("┏ jq filter ")
        .expect_row_with(&["Filter  ▏# who # and where"])
        .wait_for("octocat at /api/pets/p1")
        .snapshot("preview")
        .key(Key::Enter)
        .wait_for("jq: [.login, # the name .path] # the path")
        .wait_until("the filter's lines arrive", |screen| {
            !screen.contains("jq: running")
        })
        .expect_row_with(&["┃ octocat at /api/pets/p1"])
        .snapshot("result");
    let mut v = t.quit();
    expect_copied(
        &mut v,
        &[
            "The question: who, and where?\n",
            "The filter runs as in jq 1.",
            "\n.login  string\n",
            "\n.path  string\n",
        ],
        &["octocat", "/api/pets", "p1"],
    );
    v.finish();
}
