//! Runtime verification scenarios of the `database` feature that a TOML case
//! cannot say: a run that is interrupted, and the explorer `kurama db <DB>`
//! opens on a terminal, driven on a pseudo terminal against the SQLite
//! fixture. `tests/scenarios/main.rs` holds the naming rule and what each
//! scenario writes.

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Executor};

use crate::support::stand_in_postgres::{Answer, CANCEL, StandIn};
use crate::support::terminal_replies::TerminalKind;
use crate::support::tls_database::{LOGIN_REFUSED, Protocol, TlsDatabase};
use crate::support::tui::{self, Key};
use crate::support::{JsonExpect, OnePassword, Sandbox, Scenario, run};

/// The fixture as a `[db.*]` section, and the same file with a short
/// deadline so a statement that never ends meets it within the test.
const APP_CONFIG: &str = concat!(
    "[db.app]\nengine = \"sqlite\"\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n\n",
    "[db.slow]\nengine = \"sqlite\"\nquery_timeout_secs = 4\npath = \"",
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/db/app.sqlite3\"\n"
);
/// A statement that runs until something stops it.
const FOREVER: &str = "WITH RECURSIVE forever(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM forever) SELECT count(*) AS n FROM forever";

/// A database behind a bastion, its password in 1Password.
const REMOTE_CONFIG: &str = "\
[db.remote]
engine = \"postgresql\"
host = \"rds.internal.example.com\"
database = \"app\"
username = \"reader\"
password = \"op://Agent/db/password\"
tls = \"verify-ca\"
connect_timeout_secs = 2

[db.remote.tunnel]
kind = \"ssm\"
aws_profile = \"dev\"
instance_name = \"bastion\"
";

#[test]
fn tui_db_opens_on_a_terminal_and_exits_2_without_one() {
    let id = "tui_db_opens_on_a_terminal_and_exits_2_without_one";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG),
        tui::STANDARD,
        &["db", "app"],
    );
    t.wait_for("Tables (3)")
        .expect_text("kurama db")
        .expect_text("READ ONLY")
        .expect_text("app  sqlite")
        .expect_row_with(&["▸", "customers"])
        .expect_footer_contains("↑↓ move")
        .snapshot("opened");
    t.key(Key::Char('q'));
    let mut v = t.exit_then_run(&[&["db", "app"]]);
    // The last run is the CLI without a terminal; the first the screen.
    v.keyed_run(0, "the screen quits cleanly", |v| v.expect_exit_code(0))
        .expect_error("DB_INVALID", 2)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_db_lists_tables_columns_and_a_preview_over_one_connection() {
    let id = "tui_db_lists_tables_columns_and_a_preview_over_one_connection";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG),
        tui::STANDARD,
        &["db", "app"],
    );
    t.wait_for("Tables (3)")
        .expect_row_with(&["customers"])
        .expect_row_with(&["open_orders (view)"])
        .expect_row_with(&["orders"])
        .key(Key::End)
        .expect_row_with(&["▸", "orders"])
        .key(Key::Enter)
        .wait_for("5 rows")
        .expect_text("[Columns]")
        .expect_row_with(&["column", "declared_type", "nullable"])
        .expect_row_with(&["customer_id", "INTEGER", "customers.id"])
        .snapshot("columns")
        .key(Key::Char('p'))
        .wait_for("4 rows")
        .expect_text("[Preview]")
        .expect_row_with(&["id", "customer_id", "status", "amount", "note"])
        .expect_row_with(&["9223372036854775807", "big"])
        .expect_row_with(&["not a number"])
        .snapshot("preview")
        .key(Key::Esc)
        .key(Key::Char('/'))
        .type_text("cust")
        .wait_for("Tables 1/3  /cust_")
        .expect_row_with(&["▸", "customers"])
        .key(Key::Enter)
        .key(Key::Char('p'))
        .wait_for("日本語")
        .expect_text("[Preview]  SQL  Result  customers")
        .snapshot("filtered-preview")
        .resize(tui::SMALL)
        .expect_footer_contains("cell")
        .expect_no_text("Tables (")
        .snapshot("compact")
        .key(Key::Esc)
        .wait_for("Tables 1/3")
        .snapshot("compact-tables");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_db_runs_a_statement_and_scrolls_the_result_with_a_cell_detail() {
    let id = "tui_db_runs_a_statement_and_scrolls_the_result_with_a_cell_detail";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG)
            .with_fake_tools(),
        tui::SMALL,
        &["db", "app"],
    );
    t.wait_for("Tables (3)")
        .key(Key::Char('s'))
        .wait_for("[SQL]")
        .type_text("SELECT o.id, o.customer_id, o.status, o.amount, o.note, c.name AS customer, o.id AS id FROM orders o JOIN customers c ON c.id = o.customer_id ORDER BY o.id")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_text("4 rows")
        .expect_row_with(&["id", "customer_id", "status"])
        .snapshot("result");
    for _ in 0..5 {
        t.key(Key::Right);
    }
    t.expect_row_with(&["customer", "id"])
        .expect_row_with(&["日本語"])
        .snapshot("scrolled-right")
        .key(Key::Down)
        .key(Key::Char('y'))
        .wait_for("copied to the clipboard")
        .key(Key::Char('Y'))
        .key(Key::Left)
        .key(Key::Enter)
        .wait_for("┏ Cell ")
        .expect_text("column    note")
        .expect_row_with(&["NULL"])
        .snapshot("cell-null")
        .key(Key::Esc)
        .key(Key::Down)
        .key(Key::Enter)
        .wait_for("┏ Cell ")
        .expect_text("(empty string)")
        .snapshot("cell-empty")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    let copied = v.observed.runs[0].clipboard_calls.clone();
    v.check(
        "y copied the cell and Y the row as tab-separated text",
        copied == ["日本語", "2\t2\tpaid\t1.5\t\t日本語\t2"],
        format!("{copied:?}"),
    );
    v.finish();
}

#[test]
fn tui_db_esc_stops_a_running_statement_and_the_next_one_still_runs() {
    let id = "tui_db_esc_stops_a_running_statement_and_the_next_one_still_runs";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG),
        tui::STANDARD,
        &["db", "slow"],
    );
    t.wait_for("Tables (3)")
        .key(Key::Char('s'))
        .type_text(FOREVER)
        .key(Key::Enter)
        .wait_for("running the statement…")
        // The clock is redrawn while the statement runs.
        .wait_for("running the statement… 1 s")
        .expect_footer_contains("Esc stop")
        .snapshot("running")
        .key(Key::Esc)
        .wait_for("the database confirmed it stopped")
        .expect_text("SELECT count(*) AS n FROM forever")
        .snapshot("stopped")
        .key(Key::Ctrl('u'))
        .type_text("SELECT count(*) AS n FROM orders")
        .key(Key::Enter)
        .wait_for("[Result]")
        .expect_row_with(&["4"])
        .expect_text("1 row")
        .snapshot("next-runs")
        .key(Key::Char('s'))
        .key(Key::Ctrl('u'))
        .type_text(FOREVER)
        .key(Key::Enter)
        .wait_for("┏ Error ")
        .expect_text("timed out after 4 seconds")
        .snapshot("deadline")
        .key(Key::Enter)
        .key(Key::Esc)
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_text("2 rows");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// The list is asked for once as the screen opens. Another program that has
/// the file for itself holds it up, from the moment kurama has connected and
/// asks the terminal for its colors: this one lets it wait for them.
#[test]
fn tui_db_a_stopped_listing_can_be_asked_for_again() {
    let id = "tui_db_a_stopped_listing_can_be_asked_for_again";
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("app.sqlite3");
    std::fs::copy("tests/fixtures/db/app.sqlite3", &path).unwrap();
    // SQLite waits for the file until this deadline, and stops only then.
    let config = format!(
        "[db.shared]\nengine = \"sqlite\"\nquery_timeout_secs = 4\npath = \"{}\"\n",
        path.display()
    );
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(&config)
            .in_terminal(TerminalKind::Silent),
        tui::STANDARD,
        &["db", "shared"],
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let file = SqliteConnectOptions::new().filename(&path);
    let mut other = runtime.block_on(file.connect()).unwrap();
    t.wait_for_output("\x1b[5n");
    runtime
        .block_on(other.execute("BEGIN EXCLUSIVE"))
        .expect("nobody else has the file yet");
    t.wait_for("listing tables… 1 s")
        .expect_text("Listing the tables…")
        .key(Key::Esc)
        .wait_for("the database file stayed locked")
        .key(Key::Esc)
        .wait_for("The tables were not listed.")
        .expect_text("Enter lists them.")
        .expect_footer_contains("Enter list tables")
        .snapshot("not-listed");
    runtime.block_on(other.execute("COMMIT")).unwrap();
    t.key(Key::Enter)
        .wait_for("Tables (3)")
        .expect_row_with(&["▸", "customers"])
        .snapshot("listed");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_no_files_written();
    v.finish();
}

/// Everything that can fail before there is anything to look at fails
/// before the screen opens, with the CLI's own error: here a server that
/// does not answer, behind a tunnel that opened and was closed again.
#[test]
fn tui_db_an_unreachable_database_exits_without_opening_the_screen() {
    let id = "tui_db_an_unreachable_database_exits_without_opening_the_screen";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_fake_tools()
            .onepassword(OnePassword::Enabled)
            .with_extra_config(REMOTE_CONFIG),
        tui::WIDE,
        &["db", "remote"],
    );
    t.wait_for("error[DB_UNREACHABLE]")
        .expect_no_text("Tables")
        .snapshot("unreachable");
    let mut v = t.exit();
    v.expect_error("DB_UNREACHABLE", 1)
        .expect_sts_actions(&["AssumeRole"])
        .expect_ssm_calls(&[
            "DescribeInstanceInformation",
            "StartSession",
            "TerminateSession",
        ])
        .expect_op_calls_containing("item get db --format json --vault Agent", 1)
        .expect_no_files_written();
    v.finish();
}

/// Nobody answers the prompt. SIGINT reaches only kurama, as from a program
/// that runs it: `op` and the tunnel end with it (`no op and no
/// session-manager-plugin outlives its run`, which every scenario checks).
#[test]
fn db_sigint_ends_the_wait_for_1password() {
    let scenario = Scenario::new("db_sigint_ends_the_wait_for_1password", "database", &[])
        .with_fake_tools()
        .onepassword(OnePassword::SecretHangs)
        .with_extra_config(REMOTE_CONFIG)
        .with_extra_config("[audit]\nenabled = true\n");
    let mut sandbox = Sandbox::create(&scenario);
    let run = sandbox.run_cli_interrupted(&["db", "remote", "--query", "select 1"], |sandbox| {
        sandbox.asked_op_for("item get db")
    });
    let audit = sandbox.home.join(".local/state/kurama/audit.jsonl");
    let audited = std::fs::read_to_string(audit).unwrap_or_default();
    let mut v = sandbox.finish(scenario.id, scenario.feature, vec![run], vec![]);
    v.expect_exit_code(130)
        .expect_sts_actions(&["AssumeRole"])
        .expect_ssm_calls(&[
            "DescribeInstanceInformation",
            "StartSession",
            "TerminateSession",
        ])
        .check(
            "the audit entry has the exit code",
            audited.contains(r#""exit_code":130"#),
            audited,
        );
    // A shell shows 130 for both, and only a death ends the loop around it.
    let killed_by = v.observed.last().killed_by;
    v.check(
        "the process died of SIGINT, not with the exit code 130",
        killed_by == Some(2),
        format!("{killed_by:?}"),
    );
    v.finish();
}

/// A server that goes silent ends nothing and answers nothing, so the run ends
/// by itself: `connect_timeout_secs` for the cancel and once more for the
/// statement, or at the second Ctrl-C. What the change left behind is on
/// stdout, and `unknown` only where the COMMIT was sent.
#[test]
fn db_a_silent_server_ends_with_an_unknown_outcome() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let start = |stop_at, cancel| runtime.block_on(StandIn::start(stop_at, cancel));
    let statement = start("run DELETE", Answer::Unanswered);
    let commit = start("run COMMIT", Answer::Unanswered);
    let patient = start("run COMMIT", Answer::Unanswered);
    let read = start("run SELECT slow", Answer::Ignored);
    let section = |name: &str, server: &StandIn, patience: u64| {
        format!(
            "[db.{name}]\nengine = \"postgresql\"\nhost = \"127.0.0.1\"\nport = {}\n\
             database = \"app\"\nusername = \"writer\"\n\
             password = \"op://Agent/db/password\"\ntls = \"disable\"\n\
             connect_timeout_secs = {patience}\nquery_timeout_secs = 1\n\
             allow_write = true\n\n",
            server.port
        )
    };
    let config = section("statement", &statement, 1)
        + &section("commit", &commit, 1)
        + &section("patient", &patient, 600)
        + &section("read", &read, 1);
    let scenario = Scenario::new(
        "db_a_silent_server_ends_with_an_unknown_outcome",
        "database",
        &[],
    )
    .with_fake_tools()
    .onepassword(OnePassword::Enabled)
    .with_extra_config(&config);
    let mut sandbox = Sandbox::create(&scenario);
    let delete = |name| {
        [
            "db",
            name,
            "--execute",
            "DELETE FROM a",
            "--commit",
            "--json",
        ]
    };
    let runs = vec![
        sandbox.run_cli(&delete("statement")),
        sandbox.run_cli(&delete("commit")),
        sandbox.run_cli_interrupted_twice(
            &[&delete("patient")[..], &["--timeout", "3600"]].concat(),
            || patient.has_seen("run COMMIT"),
            || patient.has_seen(CANCEL),
        ),
        sandbox.run_cli(&["db", "read", "--query", "SELECT slow", "--json"]),
    ];
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    const UNKNOWN: &str = "what the database kept is unknown";
    for (run, key, message, outcome) in [
        (
            0,
            "silent at the statement",
            "the change was not committed",
            "not_committed",
        ),
        (1, "silent at the COMMIT", UNKNOWN, "unknown"),
        (2, "Ctrl-C twice", UNKNOWN, "unknown"),
    ] {
        v.keyed_run(run, key, |v| {
            v.expect_json_error_beside_stdout("DB_FAILED", 1)
                .expect_json_at(
                    "stderr",
                    "/error/message",
                    &JsonExpect::Contains(vec![message.into()]),
                )
                .expect_json_at(
                    "stdout",
                    "/meta/transaction/outcome",
                    &JsonExpect::Equals(outcome.into()),
                )
                .expect_json_at("stdout", "/statements", &JsonExpect::Null)
        });
    }
    v.keyed_run(3, "a read that goes on", |v| {
        v.expect_json_error("DB_FAILED", 1)
            .expect_json_at(
                "stderr",
                "/error/message",
                &JsonExpect::Contains(vec!["was not confirmed to have stopped it".into()]),
            )
            .expect_stdout_equals("")
    });
    v.finish();
}

/// A read of a server runs in a read-only transaction, which nothing of it
/// outlives. The document said `not_started`: it was asked before the read.
#[test]
fn db_a_read_of_a_server_names_the_transaction_it_ran_in() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(StandIn::start("nothing", Answer::Late));
    let config = format!(
        "[db.app]\nengine = \"postgresql\"\nhost = \"127.0.0.1\"\nport = {}\n\
         database = \"app\"\nusername = \"reader\"\n\
         password = \"op://Agent/db/password\"\ntls = \"disable\"\n",
        server.port
    );
    let scenario = Scenario::new(
        "db_a_read_of_a_server_names_the_transaction_it_ran_in",
        "database",
        &["db", "app", "--query", "SELECT 7", "--json"],
    )
    .with_fake_tools()
    .onepassword(OnePassword::Enabled)
    .with_extra_config(&config);
    let mut v = run(scenario);
    v.expect_exit_code(0);
    for (pointer, value) in [
        ("/rows/0/0", serde_json::json!(7)),
        ("/meta/transaction/read_only", serde_json::json!(true)),
        (
            "/meta/transaction/outcome",
            serde_json::json!("rolled_back"),
        ),
    ] {
        v.expect_json_at("stdout", pointer, &JsonExpect::Equals(value));
    }
    v.finish();
}

/// The section alone says where a PostgreSQL connection goes and whom it
/// trusts: the address, the authority and the client certificate that the
/// variables of libpq name are not used. A command of `exec` still gets them.
#[test]
fn db_postgres_ignores_the_connection_variables_of_libpq() {
    let directory = tempfile::tempdir().unwrap();
    let ca_file = directory.path().join("ca.pem");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let database = runtime.block_on(TlsDatabase::start(
        Protocol::Postgresql,
        "localhost",
        &ca_file,
    ));
    let section = |name: &str, tls: &str| {
        format!(
            "[db.{name}]\nengine = \"postgresql\"\nhost = \"localhost\"\nport = {}\n\
             database = \"app\"\nusername = \"reader\"\n\
             password = \"op://Agent/db/password\"\n{tls}\n\n",
            database.port
        )
    };
    let trusted = format!("ca_file = \"{}\"", ca_file.display());
    let config = section("trusted", &trusted) + &section("unknown", "");
    let scenario = Scenario::new(
        "db_postgres_ignores_the_connection_variables_of_libpq",
        "database",
        &[],
    )
    .with_fake_tools()
    .onepassword(OnePassword::Enabled)
    // Nothing listens there: the fake database is on 127.0.0.1.
    .with_env("PGHOSTADDR", "::1")
    .with_env("PGSSLROOTCERT", ca_file.display().to_string().leak())
    .with_env("PGSSLCERT", "/nowhere/client.pem")
    .with_env("PGSSLKEY", "/nowhere/client.key")
    .with_extra_config(&config);
    let mut sandbox = Sandbox::create(&scenario);
    let query = |name| ["db", name, "--query", "SELECT 1", "--json"];
    let trusted = sandbox.run_cli(&query("trusted"));
    let logins = database.logins();
    let unknown = sandbox.run_cli(&query("unknown"));
    let command = sandbox.run_cli(&["exec", "dev", "--", "/usr/bin/printenv", "PGHOSTADDR"]);
    let runs = vec![trusted, unknown, command];
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    v.keyed_run(0, "the configured host", |v| {
        v.expect_json_error("DB_REJECTED", 4).expect_json_at(
            "stderr",
            "/error/server/message",
            &JsonExpect::Equals(LOGIN_REFUSED.into()),
        )
    })
    .keyed_run(1, "an issuer the section does not name", |v| {
        v.expect_json_error("DB_UNREACHABLE", 1).expect_json_at(
            "stderr",
            "/error/message",
            &JsonExpect::Contains(vec!["UnknownIssuer".into()]),
        )
    })
    .keyed_run(2, "a command of exec", |v| {
        v.expect_exit_code(0).expect_stdout_equals("::1\n")
    });
    v.check(
        "only the first run sends a login",
        logins == 1 && database.logins() == 1,
        format!("observed {logins}, then {}", database.logins()),
    );
    v.finish();
}

/// Through a tunnel the connection goes to a local port, whatever address the
/// environment names, and the certificate still has to carry the configured
/// host, which is the default there too. A fake database that refused the login
/// is one whose certificate was accepted; the one that saw no login was refused
/// before a user name was sent. A certificate nobody trusts is another failure:
/// checking less is no answer to it.
#[test]
fn db_tunnel_verifies_the_configured_host_name() {
    const HOST: &str = "db.internal.example.com";
    const OTHER: &str = "other.example.com";
    let directory = tempfile::tempdir().unwrap();
    let ca_file = directory.path().join("ca.pem");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let start = |protocol, host| runtime.block_on(TlsDatabase::start(protocol, host, &ca_file));
    let section = |name: &str, engine: &str, database: &TlsDatabase, tls: &str| {
        format!(
            "[db.{name}]\nengine = \"{engine}\"\nhost = \"{HOST}\"\nport = {}\n\
             database = \"app\"\nusername = \"reader\"\n\
             password = \"op://Agent/db/password\"\n{tls}\n\
             [db.{name}.tunnel]\nkind = \"ssm\"\naws_profile = \"dev\"\n\
             instance_name = \"bastion\"\n\n",
            database.port
        )
    };
    let engines = [
        ("postgresql", Protocol::Postgresql),
        ("mysql", Protocol::Mysql),
    ]
    .map(|(engine, protocol)| (engine, start(protocol, HOST), start(protocol, OTHER)));
    let trusted = format!("ca_file = \"{}\"", ca_file.display());
    let chain_only = format!("{trusted}\ntls = \"verify-ca\"");
    let config: String = engines
        .iter()
        .map(|(engine, right, other)| {
            section(engine, engine, right, &trusted)
                + &section(&format!("{engine}-other"), engine, other, &trusted)
                + &section(&format!("{engine}-chain"), engine, other, &chain_only)
                + &section(&format!("{engine}-unknown"), engine, right, "")
        })
        .collect();
    let scenario = Scenario::new(
        "db_tunnel_verifies_the_configured_host_name",
        "database",
        &[],
    )
    .with_fake_tools()
    .onepassword(OnePassword::Enabled)
    .with_env("KURAMA_FAKE_PLUGIN_PORT", "requested")
    .with_env("PGHOSTADDR", "::1")
    .with_extra_config(&config);
    let mut sandbox = Sandbox::create(&scenario);
    let mut runs = Vec::new();
    let mut logins = Vec::new();
    for (engine, right, other) in &engines {
        for (name, database) in [
            (engine.to_string(), right),
            (format!("{engine}-other"), other),
            (format!("{engine}-chain"), other),
            (format!("{engine}-unknown"), right),
        ] {
            runs.push(sandbox.run_cli(&["db", &name, "--query", "SELECT 1", "--json"]));
            logins.push(database.logins());
        }
    }
    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    let accepted = JsonExpect::Equals(LOGIN_REFUSED.into());
    let names =
        |parts: &[&str]| JsonExpect::Contains(parts.iter().map(|p| p.to_string()).collect());
    for (index, (engine, ..)) in engines.iter().enumerate() {
        let first = index * 4;
        v.keyed_run(first, &format!("{engine}: its own certificate"), |v| {
            v.expect_json_error("DB_REJECTED", 4).expect_json_at(
                "stderr",
                "/error/server/message",
                &accepted,
            )
        })
        .keyed_run(first + 1, &format!("{engine}: another host's"), |v| {
            v.expect_json_error("DB_UNREACHABLE", 1)
                .expect_json_at("stderr", "/error/message", &names(&[HOST, OTHER]))
                .expect_json_at(
                    "stderr",
                    "/error/hint",
                    &names(&["set host to a name", "a person confirms"]),
                )
                .expect_json_at(
                    "stderr",
                    "/error/retry",
                    &JsonExpect::Equals("never".into()),
                )
        })
        .keyed_run(first + 2, &format!("{engine}: verify-ca"), |v| {
            v.expect_json_error("DB_REJECTED", 4).expect_json_at(
                "stderr",
                "/error/server/message",
                &accepted,
            )
        })
        .keyed_run(first + 3, &format!("{engine}: an unknown issuer"), |v| {
            v.expect_json_error("DB_UNREACHABLE", 1)
                .expect_json_at("stderr", "/error/message", &names(&["UnknownIssuer"]))
                .expect_json_at(
                    "stderr",
                    "/error/retry",
                    &JsonExpect::Equals("read_only_retry".into()),
                )
                .expect_stderr_excludes("verify-ca")
        });
    }
    v.check(
        "a refused certificate is sent no login",
        logins == [1, 0, 1, 1, 1, 0, 1, 1],
        format!("{logins:?}"),
    )
    .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_db_no_color_keeps_the_selection_and_the_read_only_badge() {
    let id = "tui_db_no_color_keeps_the_selection_and_the_read_only_badge";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG)
            .with_env("NO_COLOR", "1"),
        tui::STANDARD,
        &["db", "app"],
    );
    t.wait_for("Tables (3)")
        .expect_default_colors()
        .expect_bold_text("▸")
        .expect_bold_text("READ ONLY")
        .snapshot("list")
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_default_colors()
        .expect_bold_text("▸")
        .snapshot("preview")
        .resize(tui::WIDE)
        .expect_default_colors()
        .expect_bold_text("READ ONLY")
        .snapshot("wide");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_db_dumb_terminal_exits_2_without_control_sequences() {
    let id = "tui_db_dumb_terminal_exits_2_without_control_sequences";
    let mut t = tui::launch_command(
        Scenario::tui(id)
            .for_feature("database")
            .with_extra_config(APP_CONFIG)
            .with_env("TERM", "dumb"),
        tui::WIDE,
        &["db", "app"],
    );
    t.wait_for("error[DB_INVALID]")
        .expect_plain_output()
        .snapshot("unsupported");
    let mut v = t.exit();
    v.expect_error("DB_INVALID", 2)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

/// SQLite types values: the same digits have another order as texts than as
/// numbers, and a mix of the two has none that is known.
#[test]
fn tui_db_a_summary_orders_a_sqlite_column_by_what_it_stores() {
    let mut t = tui::launch_command(
        Scenario::tui("tui_db_a_summary_orders_a_sqlite_column_by_what_it_stores")
            .for_feature("database")
            .with_extra_config(APP_CONFIG),
        tui::SMALL,
        &["db", "app"],
    );
    t.wait_for("Tables (3)")
        .key(Key::Char('s'))
        .wait_for("[SQL]")
        .type_text("SELECT amount, trim(id + 8) AS code, id + 8 AS n FROM orders")
        .key(Key::Enter)
        .wait_for("[Result]")
        .key(Key::Char('v'))
        .key(Key::Char('v'))
        .wait_for("query  summary")
        .expect_row_with(&["▸ amount", "0         4  -        -"])
        .expect_row_with(&["  code", "0         4  10       9"])
        .expect_row_with(&["  n", "0         4  9        12"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_no_files_written();
    v.finish();
}

/// Ctrl-C while the filter of a committed change computes: the run waits for the
/// filter, 5 s at most, and says that the command had run.
#[test]
fn db_ctrl_c_beside_a_filter_lets_a_change_say_that_it_ran() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("l.db");
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/db/app.sqlite3");
    std::fs::copy(fixture, &database).unwrap();
    let config = format!("[db.l]\nengine = \"sqlite\"\npath = {database:?}\nallow_write = true\n");
    let id = "db_ctrl_c_beside_a_filter_lets_a_change_say_that_it_ran";
    let scenario = Scenario::new(id, "database", &[]).with_extra_config(&config);
    let mut sandbox = Sandbox::create(&scenario);
    let change = "UPDATE orders SET id = id";
    let filter = ["--jq", "[repeat(1)]"];
    let run = sandbox.run_cli_interrupted_beside_a_program(
        &[&["db", "l", "--execute", change, "--commit"][..], &filter].concat(),
    );
    let mut v = sandbox.finish(scenario.id, scenario.feature, vec![run], vec![]);
    v.expect_json_error("JQ_ERROR", 1)
        .expect_stderr_contains("The command had run when its filter failed")
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
