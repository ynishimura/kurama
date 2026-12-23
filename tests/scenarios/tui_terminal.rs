//! Runtime verification scenarios of how the TUI fits the terminal it runs
//! in: its background, whole frames, and the mouse.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use vt100::Color::{Default as TerminalOwn, Rgb};

use crate::support::Scenario;
use crate::support::terminal_replies::TerminalKind;
use crate::support::tui::{self, Key};

/// Panel titles and keys (asagi) on a dark ground, and their counterpart.
const HIGHLIGHT: vt100::Color = Rgb(0x00, 0xA3, 0xAF);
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
