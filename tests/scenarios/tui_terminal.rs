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
    t.wait_for("What you can use (3)")
        .wait_for_text_colors("What you can use (3)", LIGHT_HIGHLIGHT, TerminalOwn)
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
fn tui_a_terminal_that_answers_nothing_keeps_the_dark_palette() {
    let mut t = tui::launch(
        Scenario::tui("tui_a_terminal_that_answers_nothing_keeps_the_dark_palette")
            .in_terminal(TerminalKind::Silent),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .wait_for_text_colors("What you can use (3)", HIGHLIGHT, TerminalOwn)
        .key(Key::Down)
        .expect_row_with(&["▸", "aws", "dev"])
        .snapshot("home");
    let mut v = t.quit();
    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

/// The system's resolver answers when it likes, and holds a thread of kurama
/// until then: neither key that quits waits for it.
#[test]
fn tui_quits_while_a_host_name_is_looked_up() {
    let id = "tui_quits_while_a_host_name_is_looked_up";
    let home = |key| {
        let mut t = tui::launch(
            Scenario::tui(id)
                .with_hanging_lookups()
                .with_env("AWS_ENDPOINT_URL_STS", "https://sts.example.com"),
            tui::STANDARD,
        );
        t.wait_for("What you can use (3)")
            .key(Key::Down)
            .key(Key::Enter)
            .wait_for("Assuming the role of dev")
            .wait_for_lookup("sts.example.com")
            .key(key);
        t
    };
    let explorer = |config, waiting, keys: &[Key], quit| {
        let mut t = tui::launch_command(
            Scenario::tui(id)
                .with_hanging_lookups()
                .with_extra_config(config),
            tui::STANDARD,
            &["api", "pets"],
        );
        for key in keys {
            t.wait_for("Petstore 1.2.0").key(*key);
        }
        t.wait_for(waiting)
            .wait_for_lookup("api.example.com")
            .key(quit);
        t
    };
    let description = "[api.pets]\nbase_url = \"https://api.example.com\"\n\
                       openapi = \"https://api.example.com/openapi.json\"\n";
    let request = "[api.pets]\nbase_url = \"https://api.example.com\"\n\
                   openapi = \"{fixtures}/petstore.json\"\n";
    let send = [Key::Enter, Key::Enter];
    let history: &[&str] = &["home/.local/state/kurama/history/pets.jsonl"];
    for (mut t, written) in [
        (home(Key::Char('q')), &[][..]),
        (home(Key::Ctrl('c')), &[]),
        (
            explorer(description, "Loading the API", &[], Key::Char('q')),
            &[],
        ),
        (explorer(request, "Sending", &send, Key::Ctrl('c')), history),
    ] {
        t.wait_for_exit().expect_restored_terminal();
        let mut v = t.exit();
        v.expect_exit_code(0)
            .expect_sts_actions(&[])
            .expect_files_written(written);
        v.finish();
    }
}

/// The reports of a finger still gliding when kurama ends are not typed into
/// the shell that follows.
#[test]
fn tui_leaving_while_the_wheel_turns_types_nothing_into_the_shell() {
    let mut t = tui::launch_zsh_wrapper(
        Scenario::tui("tui_leaving_while_the_wheel_turns_types_nothing_into_the_shell")
            .in_terminal(TerminalKind::TurningWheel),
        tui::STANDARD,
    );
    t.type_text("kurama; print -r -- \"quit=$?\"")
        .key(Key::Enter)
        .wait_for("What you can use (3)")
        .key(Key::Char('q'))
        .wait_for("quit=0")
        .type_text("kurama; print -r -- \"signal=$?\"")
        .expect_command_line("kurama; print -r -- \"signal=$?\"")
        .key(Key::Enter)
        .wait_for("What you can use (3)")
        .send_sigterm()
        .wait_for("signal=143")
        .type_text("print -r -- after")
        .expect_command_line("print -r -- after")
        .expect_no_text("40;12M")
        .expect_mouse_captures(&[true, false, true, false])
        .snapshot("shell");
    let mut v = t.exit_zsh();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_sigterm_gives_the_terminal_back() {
    let mut t = tui::launch(
        Scenario::tui("tui_sigterm_gives_the_terminal_back"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)");
    let mut v = t.end_by_sigterm();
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
    t.wait_for("What you can use (3)")
        .key(Key::Down)
        .key(Key::Tab)
        .wait_for("AWS profiles (3)");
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

/// Keys that are held come faster than a slow frame is drawn: the frames
/// between them are left out, and the last one shows them all.
#[test]
fn tui_queued_keys_are_drawn_once() {
    let mut t = tui::launch(
        Scenario::tui("tui_queued_keys_are_drawn_once"),
        tui::STANDARD,
    );
    t.wait_for("What you can use (3)")
        .expect_row_with(&["▸", "aws", "default"]);
    let before = t.frames_drawn();
    let (down, home) = ("\x1b[B", "\x1b[H");
    t.type_text(&format!("{}{home}{down}", down.repeat(40)))
        .wait_for("▸   aws  dev ");
    let frames = t.frames_drawn() - before;
    // A slow machine hands the keys over in pieces, and each may be one.
    t.check(
        "42 keys are far fewer frames",
        (1..=20).contains(&frames),
        format!("{frames} frames"),
    )
    .snapshot("after-the-keys");
    // A click that comes with the key before it finds what that key drew: the
    // list is under the help by then. While the first keys are drawn the others
    // arrive, so that it waits behind the last.
    let click = t
        .mouse_report(Mouse::Click, "ops-mfa")
        .expect("it is listed");
    t.type_text(&format!("{}?{click}", format!("{home}{down}").repeat(10)))
        .wait_for("Shift-drag")
        .key(Key::Esc)
        .expect_row_with(&["▸", "aws", "dev"]);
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
    t.wait_for("What you can use (3)")
        .mouse(Mouse::Click, "ops-mfa")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .mouse(Mouse::Click, "ops-mfa")
        .expect_text("What you can use (3)")
        .snapshot("row")
        .mouse(Mouse::WheelUp, "What you can use")
        .expect_row_with(&["▸", "aws", "dev"])
        // The details do not scroll.
        .mouse(Mouse::WheelUp, "Details")
        .expect_row_with(&["▸", "aws", "dev"])
        .mouse(Mouse::WheelDown, "What you can use")
        .expect_row_with(&["▸", "aws", "ops-mfa"])
        .mouse(Mouse::Click, " 3 API ")
        .wait_for("APIs (0)")
        .snapshot("tab")
        // A click on a provider selects it and asks nothing.
        .mouse(Mouse::Click, "linear-oauth")
        .expect_row_with(&["▸", "api", "linear-oauth"])
        // A click beside every row and tab selects nothing.
        .mouse(Mouse::Click, "鞍馬")
        .expect_row_with(&["▸", "api", "linear-oauth"])
        .mouse(Mouse::Click, " 1 AWS ")
        .wait_for("AWS profiles (3)")
        .mouse(Mouse::Click, "ops-mfa")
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
    t.wait_for("What you can use (3)")
        .mouse(Mouse::Click, "ops-mfa")
        .expect_row_with(&["▸", "aws", "default"])
        .expect_mouse_captures(&[])
        .snapshot("home")
        .key(Key::Char('q'))
        .wait_for_exit();
    // No report of the mouse is on its way: only the start asks something.
    let questions = String::from_utf8_lossy(&t.raw_output())
        .matches("\x1b[5n")
        .count();
    t.check(
        "leaving asks nothing",
        questions == 1,
        questions.to_string(),
    );
    let mut v = t.exit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

#[test]
fn tui_activity_obeys_mouse_false() {
    let mut t = tui::launch_command(
        Scenario::tui("tui_activity_obeys_mouse_false")
            .for_feature("audit")
            .with_extra_config("\n[tui]\nmouse = false\n"),
        tui::STANDARD,
        &["audit", "--watch"],
    );
    t.wait_for("Calls (0)").expect_mouse_captures(&[]);
    let mut v = t.quit();
    v.expect_exit_code(0).expect_sts_actions(&[]);
    v.finish();
}

/// `$EDITOR` gets the terminal as the shell would give it.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_mouse_is_released_while_the_editor_is_open() {
    let editor = format!(
        "stty raw -echo min 0 time 5; (echo typed:; dd count=1 2>/dev/null) >\"$HOME/typed\"; \
         stty sane; {FAKE_EDITOR}"
    );
    let mut t = tui::launch_command(
        Scenario::tui("tui_mouse_is_released_while_the_editor_is_open")
            .in_terminal(TerminalKind::TurningWheel)
            .with_env("EDITOR", editor.leak())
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
        .expect_mouse_captures(&[true, false, true]);
    let typed = t.home_file("typed");
    t.check("nothing is typed into it", typed == "typed:\n", typed)
        .snapshot("edited")
        .key(Key::Esc)
        .wait_for("Operations (5)");
    let mut v = t.quit();
    v.expect_exit_code(0);
    let sent = v.observed.last().api_calls.len();
    v.check("no click sent a request", sent == 0, format!("{sent}"));
    v.finish();
}

/// The panic is in the middle of a frame, and what it says is below the shell's
/// prompt, not on the screen that is gone.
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
        .expect_text("injected failure at draw")
        .expect_text("This is a bug in kurama. Report the lines above, less anything private, at")
        .snapshot("panicked");
    let mut v = t.exit();
    v.expect_exit_code(101)
        .expect_sts_actions(&[])
        .expect_no_files_written();
    v.finish();
}

/// Nothing would answer the screen any more.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn tui_a_panic_of_a_request_ends_the_screen() {
    let mut t = tui::launch_command(
        Scenario::tui("tui_a_panic_of_a_request_ends_the_screen")
            .with_extra_config(
                "[api.public]\nbase_url = \"{server}/api\"\nopenapi = \"/nowhere.json\"\n",
            )
            .with_env("KURAMA_TEST_TERMINAL_FAILS_AT", "request"),
        tui::STANDARD,
        &["api", "public"],
    );
    t.wait_for_exit()
        .expect_restored_terminal()
        .expect_text("injected failure at request")
        .expect_text("This is a bug in kurama. Report the lines above, less anything private, at");
    let mut v = t.exit();
    v.expect_exit_code(101).expect_no_files_written();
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
        // The rows have the keys, and then the tables.
        .mouse(Mouse::WheelUp, "events (jsonl)")
        .expect_row_with(&["▸", "orders (parquet)"])
        .mouse(Mouse::WheelDown, "購入")
        .expect_row_with(&["▸", "orders (parquet)"])
        .expect_row_with(&["▸", "002"])
        .mouse(Mouse::Click, "購入");
    // The wheel that comes with Enter finds the box over the tables. While the
    // first keys are drawn the others arrive, so that it waits behind Enter.
    let wheel = t
        .mouse_report(Mouse::WheelDown, "events (jsonl)")
        .expect("it is listed");
    t.type_text(&format!("{}\r{wheel}", "\x1b[B\x1b[A".repeat(10)))
        .wait_for("┏ Cell ")
        .expect_text("column    event")
        .key(Key::Esc)
        .expect_footer_contains("Esc tables")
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
        .mouse(Mouse::Click, "public GET")
        .expect_row_with(&["▸", "GET", "200"])
        .snapshot("calls");
    let mut v = t.quit();
    v.keyed_run(2, "the screen quits cleanly", |v| v.expect_exit_code(0));
    v.finish();
}
