//! Runtime verification scenarios of the `cli-entry` feature that a TOML case
//! cannot state: the binary started with no arguments on a terminal.

use std::io::{BufRead, BufReader, Write};

use crate::support::tui;
use crate::support::{ApiFake, Sandbox, Scenario};
use rustix::process::Signal;

#[test]
fn cli_without_arguments_opens_tui_in_terminal() {
    // No arguments on a terminal: the parser yields the TUI, dispatch starts
    // it, and nothing is assumed, read from 1Password or written until a key
    // asks for it. The failing side, no terminal, is the case
    // `cli_without_command_or_terminal_exits_2_with_hint`.
    let mut t = tui::launch(
        Scenario::tui("cli_without_arguments_opens_tui_in_terminal").for_feature("cli-entry"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_footer_contains("q quit")
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
#[test]
fn cli_non_interactive_on_a_pty_exits_2_instead_of_opening_the_tui() {
    // A harness that runs kurama on a pseudo terminal for an agent sets
    // KURAMA_AGENT: no arguments is then the same usage error as a pipe,
    // before raw mode or the alternate screen, instead of a screen nobody
    // reads.
    let mut t = tui::launch(
        Scenario::tui("cli_non_interactive_on_a_pty_exits_2_instead_of_opening_the_tui")
            .for_feature("cli-entry")
            .with_env("KURAMA_AGENT", "1"),
        // The hint on one line.
        tui::Size {
            cols: 240,
            rows: 40,
        },
    );
    t.wait_for("error[TERMINAL_REQUIRED]")
        .expect_text("hint: run `kurama status`")
        .expect_text("KURAMA_AGENT is set")
        .expect_plain_output()
        .snapshot("refused");
    let mut v = t.exit();
    v.expect_error("TERMINAL_REQUIRED", 2)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn cli_non_interactive_never_rewrites_a_progress_line() {
    // The same slow scan that shows `# scanning 1s` to a person
    // (`data_tty_reports_elapsed_seconds_while_the_engine_runs`) shows an
    // agent's pseudo terminal only the error line.
    let mut t = tui::launch_command(
        Scenario::tui("cli_non_interactive_never_rewrites_a_progress_line")
            .for_feature("cli-entry")
            .with_env("KURAMA_AGENT", "1"),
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
            "2",
        ],
    );
    t.wait_for("error[DATA_FAILED]");
    let raw = String::from_utf8_lossy(&t.raw_output()).into_owned();
    let mut v = t.exit();
    v.expect_error("DATA_FAILED", 1)
        .expect_sts_actions(&[])
        .expect_op_calls(0);
    // The line discipline puts `\r` before every `\n`; any other `\r` is kurama's.
    let rewritten = raw.replace("\r\n", "\n").contains('\r');
    v.check(
        "no progress line and no carriage return of kurama's own",
        !raw.contains("# scanning") && !rewritten,
        raw,
    );
    v.finish();
}

/// kurama listens for the signals that end it; the command `exec` turns it
/// into gets them as kurama was started with them, the ones `nohup` or a
/// script had ignored too.
#[test]
fn exec_command_gets_its_signals_as_kurama_got_them() {
    let mut t = tui::launch_shell(
        Scenario::tui("exec_command_gets_its_signals_as_kurama_got_them").for_feature("exec"),
        tui::STANDARD,
        r#"
        "$KURAMA" exec dev -- /bin/sh -c 'kill -TERM $$'; echo "ended=$?"
        trap '' TERM
        "$KURAMA" exec dev -- /bin/sh -c 'kill -TERM $$; echo went on'
        "#,
    );
    t.wait_for("ended=143").wait_for("went on");
    let mut v = t.exit();
    v.expect_exit_code(0)
        .expect_sts_actions(&["AssumeRole", "AssumeRole"])
        .expect_no_files_written();
    v.finish();
}

/// A signal that comes after kurama last waited for anything still ends it: the
/// command does not start. The audit log is a pipe nobody reads, which holds
/// kurama in the last step before exec(2) until the signal is there.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn exec_starts_no_command_after_a_signal() {
    let scenario = Scenario::new("exec_starts_no_command_after_a_signal", "exec", &[])
        .with_token_store()
        .with_extra_config(
            "[audit]\nenabled = true\n\n[auth.svc]\nkind = \"oauth\"\n\
             grant_type = \"client_credentials\"\ntoken_url = \"{server}/oauth/token\"\n\
             client_id = \"svc-client\"\n",
        );
    let mut sandbox = Sandbox::create(&scenario);
    let audit = sandbox.home.join(".local/state/kurama/audit.jsonl");
    std::fs::create_dir_all(audit.parent().unwrap()).unwrap();
    let made = std::process::Command::new("/usr/bin/mkfifo")
        .arg(&audit)
        .status();
    assert!(made.expect("mkfifo runs").success());
    let pipe = std::cell::OnceCell::new();
    let run = sandbox.run_cli_signalled(
        &["exec", "svc", "--", "/bin/echo", "the command ran"],
        Signal::TERM,
        |sandbox| {
            let stored = sandbox.stores_a_token();
            if stored {
                // From here to the pipe it takes no time worth waiting for.
                // Too short a pause shows less, and fails nothing.
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            stored
        },
        // Open for both ends it waits for nobody, and keeps what kurama writes
        // until the run has ended.
        |_| {
            let mut both_ends = std::fs::OpenOptions::new();
            pipe.set(both_ends.read(true).write(true).open(&audit).unwrap())
                .unwrap();
        },
    );
    let mut pipe = pipe.into_inner().unwrap();
    pipe.write_all(b"\n").unwrap();
    let mut entry = String::new();
    BufReader::new(pipe).read_line(&mut entry).unwrap();
    std::fs::remove_file(&audit).unwrap();
    let mut v = sandbox.finish(scenario.id, scenario.feature, vec![run], vec![]);
    v.expect_exit_code(143)
        .expect_stdout_empty()
        .expect_token_grants(&["client_credentials"]);
    v.check(
        "the run has its audit entry",
        entry.contains(r#""command":"exec""#),
        entry,
    );
    v.finish();
}

/// `kurama … | head` is how an agent looks at a long answer: what the reader
/// left is dropped, the command goes on to its end and says what became of it,
/// and no page is fetched that nobody reads.
#[test]
fn cli_output_closed_early_ends_quietly() {
    let mut t = tui::launch_shell(
        Scenario::tui("cli_output_closed_early_ends_quietly")
            .for_feature("cli-entry")
            .api(ApiFake::Pages)
            .with_extra_config(
                "[audit]\nenabled = true\n\n[api.public]\nbase_url = \"{server}/api\"\n",
            ),
        tui::STANDARD,
        r#"
        run() { "$KURAMA" "$@" 2> "$HOME/errors"; echo "ended=$? said=$(wc -c < "$HOME/errors" | tr -d ' ')" >&2; }
        run agent | head -1
        run agent --json | exec 0<&-
        { sleep 0.5; run api public '/items?pages=5' --pages 5; } | exec 0<&-
        echo finished
        "#,
    );
    t.wait_for("finished");
    let screen = t.screen_text();
    t.check(
        "three commands ended with 0 and nothing on stderr",
        screen.matches("ended=0 said=0").count() == 3,
        screen,
    );
    let mut v = t.exit_then_run(&[&[
        "audit",
        "--jq",
        ".entries[] | [.command, .exit_code] | @csv",
    ]]);
    v.keyed_run(0, "one page", |v| {
        v.expect_exit_code(0).expect_api_call_count(1)
    });
    v.keyed_run(1, "recorded", |v| v.expect_stdout_contains("\"api\",0\n"));
    v.finish();
}

/// A write to stdout that fails, on a full disk for one, is the error of a run
/// that did what it was asked: the call is recorded, and nothing panics.
#[test]
fn cli_output_that_fails_is_an_error_after_the_call_is_recorded() {
    let mut t = tui::launch_shell(
        Scenario::tui("cli_output_that_fails_is_an_error_after_the_call_is_recorded")
            .for_feature("cli-entry")
            .api(ApiFake::Pages)
            .with_extra_config(
                "[audit]\nenabled = true\n\n[api.public]\nbase_url = \"{server}/api\"\n",
            ),
        tui::STANDARD,
        // The limit is on the size of a file: the pipes keep working.
        r#"
        trap '' XFSZ
        exec 3> "$HOME/full"
        head -c 1024 /dev/zero >&3
        (ulimit -f 1; "$KURAMA" api public '/items?pages=5' --pages 5 >&3; echo "ended=$?") 2>&1 | sed 's/^error\[/said [/'
        echo finished
        "#,
    );
    t.wait_for("finished");
    let screen = t.screen_text();
    t.check(
        "the run says what failed and exits 1",
        screen.contains("[OUTPUT_FAILED]: stdout did not take") && screen.contains("ended=1"),
        screen,
    );
    let failed = r#".entries[] | select(.error_code == "OUTPUT_FAILED") | .command"#;
    let mut v = t.exit_then_run(&[&["audit", "--jq", failed]]);
    v.keyed_run(0, "one page", |v| {
        v.expect_exit_code(0).expect_api_call_count(1)
    });
    v.keyed_run(1, "recorded", |v| v.expect_stdout_contains("api\n"));
    v.finish();
}
