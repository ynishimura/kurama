//! Runtime verification scenarios of how the TUI fits the terminal it runs
//! in: its background, whole frames, and the mouse.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use vt100::Color::{Default as TerminalOwn, Rgb};

use super::api_explorer::PETSTORE_FILE_CONFIG;
use super::local_analytics::LAKE_CONFIG;
use crate::support::terminal_replies::TerminalKind;
use crate::support::tui::{self, Key, Mouse};
use crate::support::{FAKE_EDITOR, Scenario, s3_browse};

/// Panel titles and keys (asagi) on a dark ground, and their counterpart.
const HIGHLIGHT: vt100::Color = Rgb(0x00, 0xAE, 0xBA);
const LIGHT_HIGHLIGHT: vt100::Color = Rgb(0x00, 0x68, 0x7C);

#[test]
fn tui_light_background_uses_the_light_palette() {
    let mut t = tui::launch(
        Scenario::tui("tui_light_background_uses_the_light_palette")
            .in_terminal(TerminalKind::Light),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .wait_for_text_colors("Profiles (3)", LIGHT_HIGHLIGHT, TerminalOwn)
        .wait_for_text_colors("move", Rgb(0x59, 0x54, 0x55), TerminalOwn)
        // The selection is its own ground, and stays.
        .wait_for_text_colors("▸", Rgb(0xEA, 0xF4, 0xFC), Rgb(0x1E, 0x50, 0xA2))
        .key(Key::Char('r'))
        .wait_for_text_colors("readonly", Rgb(0xEA, 0xF4, 0xFC), LIGHT_HIGHLIGHT)
        .snapshot("home")
        .key(Key::Char('?'))
        .wait_for("Help")
        .snapshot("help")
        .key(Key::Esc);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_a_terminal_without_a_color_answer_keeps_the_dark_palette() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_terminal_without_a_color_answer_keeps_the_dark_palette")
            .in_terminal(TerminalKind::WithoutColors),
        tui::STANDARD,
    );
    // The digits of what it did answer, DA1, are no key: `6` is a tab.
    t.wait_for("Profiles (3)")
        .wait_for_text_colors("Profiles (3)", HIGHLIGHT, TerminalOwn)
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_a_terminal_that_answers_nothing_keeps_the_dark_palette() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_terminal_that_answers_nothing_keeps_the_dark_palette")
            .in_terminal(TerminalKind::Silent),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .wait_for_text_colors("Profiles (3)", HIGHLIGHT, TerminalOwn)
        // Alt+`]` starts as an answer does, and holds back no key after it.
        .type_text("\x1b]")
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_keys_typed_while_the_terminal_answers_are_kept() {
    let mut t = tui::launch(
        Scenario::tui("tui_keys_typed_while_the_terminal_answers_are_kept")
            .in_terminal(TerminalKind::LightWhileTyping("j", "\x1b[B")),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .wait_until("both keys moved the selection", |screen| {
            screen
                .lines()
                .any(|line| line.contains('▸') && line.contains("ops-mfa"))
        })
        .wait_for_text_colors("Profiles (3)", LIGHT_HIGHLIGHT, TerminalOwn)
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_a_late_color_answer_is_applied_and_typed_nowhere() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_late_color_answer_is_applied_and_typed_nowhere")
            .in_terminal(TerminalKind::DistantLight),
        tui::STANDARD,
    );
    // Its `1` and `r` are the home screen's keys for a tab and the readonly
    // mode, and its `:` opens the palette.
    t.wait_for("Profiles (3)")
        .wait_for_text_colors("Profiles (3)", LIGHT_HIGHLIGHT, TerminalOwn)
        .expect_no_text("Go to")
        .wait_for_text_colors("readonly", Rgb(0x59, 0x54, 0x55), TerminalOwn)
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// The answer is on its way when `q` ends kurama: it is not typed into the
/// shell that follows.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "real zsh on macOS")]
fn tui_quitting_before_the_color_answer_leaves_nothing_for_the_shell() {
    let mut t = tui::launch_zsh_wrapper(
        Scenario::tui("tui_quitting_before_the_color_answer_leaves_nothing_for_the_shell")
            .in_terminal(TerminalKind::DistantLightAfterQuit),
        tui::STANDARD,
    );
    t.type_text("kurama; print -r -- \"exit=$?\"")
        .key(Key::Enter)
        .wait_for("exit=0")
        .type_text("print -r -- after")
        .expect_command_line("print -r -- after")
        .expect_no_text("rgb:")
        .snapshot("shell");
    let mut v = t.exit_zsh();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// The reports of a finger still gliding when `q` ends kurama are not typed
/// into the shell that follows.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "real zsh on macOS")]
fn tui_quitting_while_the_wheel_turns_leaves_nothing_for_the_shell() {
    let mut t = tui::launch_zsh_wrapper(
        Scenario::tui("tui_quitting_while_the_wheel_turns_leaves_nothing_for_the_shell")
            .in_terminal(TerminalKind::GlidingMouse),
        tui::STANDARD,
    );
    t.type_text("kurama; print -r -- \"exit=$?\"")
        .key(Key::Enter)
        .wait_for("Profiles (3)")
        .key(Key::Char('q'))
        .wait_for("exit=0")
        .type_text("print -r -- after")
        .expect_command_line("print -r -- after")
        .expect_no_text("40;12M")
        .snapshot("shell");
    let mut v = t.exit_zsh();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_sigterm_ends_a_screen_whose_terminal_reads_nothing() {
    // Without the mouse, which nobody could tell the terminal to take back.
    let mut t = tui::launch(
        Scenario::tui("tui_sigterm_ends_a_screen_whose_terminal_reads_nothing")
            .with_extra_config("[tui]\nmouse = false\n"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)");
    let mut v = t.end_unread_by_signal("TERM", 143);
    v.expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_sigterm_gives_the_terminal_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_sigterm_gives_the_terminal_back"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)");
    let mut v = t.end_by_signal("TERM", 143);
    v.expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_sigint_gives_the_terminal_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_sigint_gives_the_terminal_back"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)");
    let mut v = t.end_by_signal("INT", 130);
    v.expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_sighup_gives_the_terminal_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_sighup_gives_the_terminal_back"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)");
    let mut v = t.end_by_signal("HUP", 129);
    v.expect_sts_actions(&[]);
    v.finish();
}

/// A terminal shows a frame between the two marks of a synchronized update
/// at once; one that does not know them ignores them.
#[test]
fn tui_every_frame_is_one_synchronized_update() {
    let mut t = tui::launch(
        Scenario::tui("tui_every_frame_is_one_synchronized_update"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .key(Key::Down)
        .key(Key::Tab)
        .wait_for("Auth sources");
    let output = String::from_utf8_lossy(&t.raw_output()).into_owned();
    let mut updates = output.split("\x1b[?2026h");
    let mut outside = updates.next().unwrap_or_default().to_owned();
    let mut frames = 0;
    for update in updates {
        frames += 1;
        match update.split_once("\x1b[?2026l") {
            Some((_, after)) => outside.push_str(after),
            None => outside.push_str("an update left open"),
        }
    }
    t.check(
        "every frame is drawn inside a synchronized update",
        frames >= 3 && !outside.contains("38;2;") && !outside.contains("left open"),
        format!("{frames} updates, and outside of them {outside:?}"),
    );
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// The wheel and a click move the selection and the tab, and nothing more:
/// the profile clicked twice is not assumed.
#[test]
fn tui_mouse_selects_a_row_and_a_tab() {
    let mut t = tui::launch(
        Scenario::tui("tui_mouse_selects_a_row_and_a_tab"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .mouse(Mouse::Click, "ops-mfa")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .mouse(Mouse::Click, "ops-mfa")
        .expect_text("Profiles (3)")
        .snapshot("row")
        .mouse(Mouse::WheelUp, "Profiles")
        .expect_row_with(&["▸", "aws", "dev"])
        .mouse(Mouse::WheelDown, "Profiles")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .mouse(Mouse::Click, " 2 Auth ")
        .wait_for("Auth sources")
        .snapshot("tab")
        // A click beside every row and tab selects nothing.
        .mouse(Mouse::Click, "鞍馬")
        .expect_text("Auth sources")
        .mouse(Mouse::Click, " 1 AWS ")
        .wait_for("Profiles (3)")
        .key(Key::Char('?'))
        .wait_for("Shift-drag")
        // The list under the help is out of reach.
        .mouse(Mouse::Click, "default")
        .expect_text("Shift-drag")
        .snapshot("help")
        .key(Key::Esc)
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .expect_mouse_captures(&[true]);
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    v.finish();
}

#[test]
fn tui_mouse_false_leaves_the_mouse_to_the_terminal() {
    let mut t = tui::launch(
        Scenario::tui("tui_mouse_false_leaves_the_mouse_to_the_terminal")
            .with_extra_config("\n[tui]\nmouse = false\n"),
        tui::STANDARD,
    );
    t.wait_for("Profiles (3)")
        .mouse(Mouse::Click, "ops-mfa")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_mouse_captures(&[])
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// `$EDITOR` gets the terminal as the shell would give it.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_mouse_is_released_while_the_editor_is_open() {
    let mut t = tui::launch_command(
        Scenario::tui("tui_mouse_is_released_while_the_editor_is_open")
            .with_env("EDITOR", FAKE_EDITOR)
            .with_extra_config(PETSTORE_FILE_CONFIG),
        tui::STANDARD,
        &["api", "pets"],
    );
    t.wait_for("Operations (5)")
        .mouse(Mouse::Click, "pets/create")
        .expect_row_with(&["▸", "POST", "pets/create"])
        .key(Key::Enter)
        .wait_for("┏ pets/create  POST /pets ")
        .expect_mouse_captures(&[true])
        .key(Key::Ctrl('e'))
        .wait_for("body updated")
        .expect_mouse_captures(&[true, false, true])
        .snapshot("edited")
        .key(Key::Esc)
        .wait_for("Operations (5)");
    let mut v = t.quit();
    v.expect_exit_code(0);
    let sent = v.observed.last().api_calls.len();
    v.check("no click sent a request", sent == 0, format!("{sent}"));
    v.finish();
}

/// The panic is in the middle of a frame.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_panic_gives_the_terminal_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_panic_gives_the_terminal_back")
            .with_env("KURAMA_TEST_TERMINAL_FAILS_AT", "draw"),
        tui::STANDARD,
    );
    t.wait_for_exit()
        .expect_mouse_captures(&[true, false])
        .expect_restored_terminal()
        .snapshot("panicked");
    let mut v = t.exit();
    v.expect_exit_code(101)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_failed_start_gives_the_mouse_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_failed_start_gives_the_mouse_back")
            .with_env("KURAMA_TEST_TERMINAL_FAILS_AT", "mouse"),
        tui::STANDARD,
    );
    t.wait_for("error[")
        .expect_text("injected failure at mouse")
        .expect_mouse_captures(&[true, false])
        .expect_restored_terminal()
        .snapshot("failed");
    let mut v = t.exit();
    v.expect_exit_code(1).expect_sts_actions(&[]);
    v.finish();
}

#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_mouse_selects_a_table_a_cell_and_a_tab() {
    let mut t = tui::launch_command(
        Scenario::tui("tui_mouse_selects_a_table_a_cell_and_a_tab").with_extra_config(LAKE_CONFIG),
        tui::STANDARD,
        &["data", "lake"],
    );
    t.wait_for("Tables (2)")
        .mouse(Mouse::Click, "events (jsonl)")
        .expect_row_with(&["▸", "events (jsonl)"])
        .key(Key::Char('p'))
        .wait_for("[Preview]")
        .expect_text("3 rows")
        .mouse(Mouse::Click, "購入")
        .key(Key::Enter)
        .wait_for("┏ Cell ")
        .expect_text("column    event")
        .key(Key::Esc)
        .mouse(Mouse::Click, "SQL")
        .expect_text("[SQL]")
        .snapshot("sql")
        .mouse(Mouse::Click, "orders (parquet)")
        .expect_row_with(&["▸", "orders (parquet)"]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// The down key lists the next page from the last row; a click there does
/// not ask S3 for anything.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_mouse_on_s3_rows_sends_no_request() {
    let mut t = tui::launch_command(
        s3_browse::explorer_scenario("tui_mouse_on_s3_rows_sends_no_request"),
        tui::STANDARD,
        &["s3", "walk"],
    );
    t.wait_for("List (2)")
        .mouse(Mouse::Click, "reports/")
        .expect_row_with(&["▸", "reports/"])
        .mouse(Mouse::Click, "other/")
        .expect_row_with(&["▸", "other/"])
        .snapshot("list");
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&["AssumeRole"]);
    let calls = &v.observed.last().api_calls;
    let (lists, reads) = (s3_browse::listings(calls), s3_browse::gets(calls));
    v.check(
        "one listing, and nothing for the clicks",
        (lists, reads) == (1, 0),
        format!("{lists} listings, {reads} GETs"),
    );
    v.finish();
}

#[test]
fn tui_mouse_selects_a_call_of_the_activity() {
    let mut t = tui::launch_command_for_a_person(
        Scenario::tui("tui_mouse_selects_a_call_of_the_activity")
            .with_extra_config("[api.public]\nbase_url = \"{server}/api\"\n")
            .with_env("KURAMA_AGENT", "1")
            .then_run(&["api", "public", "/user"])
            .then_run(&["api", "public", "/items", "-d", "{\"name\":\"x\"}"]),
        tui::STANDARD,
        &["audit", "--watch"],
    );
    t.wait_for("Calls (2)")
        .expect_row_with(&["▸", "POST"])
        .mouse(Mouse::Click, "200")
        .expect_row_with(&["▸", "GET", "200"])
        .snapshot("calls");
    let mut v = t.quit();
    v.keyed_run(2, "the screen quits cleanly", |v| v.expect_exit_code(0));
    v.finish();
}
