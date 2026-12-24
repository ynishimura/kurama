//! Tests of the drawn dialog that its snapshots do not show: what is on
//! screen after scrolling and typing.

use super::*;
use crate::shell::tui::clicks::ClickTarget;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::update::{Screen, TuiModel, tea_update};
use crate::shell::tui::testing::{buffer_lines, fixtures, render_frame};
use crossterm::event::{KeyCode, KeyEvent};

fn drawn(model: &TuiModel, width: u16, height: u16) -> Vec<String> {
    let Screen::AddProvider(dialog) = &model.screen else {
        panic!("{:?}", model.screen);
    };
    buffer_lines(&render_frame(width, height, |frame| {
        render(frame, dialog);
    }))
}

fn shows(lines: &[String], text: &str) -> bool {
    lines.iter().any(|line| line.contains(text))
}

/// `Home` and `End` reach both ends of a preview at any size, by the keys and
/// by the wheel.
#[test]
fn both_ends_of_a_preview_can_be_read_on_any_terminal() {
    let press = |model, code: KeyCode| tea_update(model, TuiMessage::Key(code.into())).model;
    for (width, height) in [(80, 24), (60, 16), (40, 14)] {
        let top = press(fixtures::add_provider_preview(), KeyCode::Home);
        let lines = drawn(&top, width, height);
        assert!(shows(&lines, "Ctrl-S tries the token at"), "{lines:#?}");
        let border = lines.iter().position(|line| line.contains('┗'));
        let mut wheeled = top.clone();
        for _ in 0..40 {
            let arrow = KeyCode::Down;
            let wheel = ClickTarget::Wheel {
                pane: Pane::Detail,
                arrow,
            };
            wheeled = tea_update(wheeled, TuiMessage::Clicked(wheel)).model;
        }
        for bottom in [press(top, KeyCode::End), wheeled] {
            let lines = drawn(&bottom, width, height);
            assert!(shows(&lines, "2026-03-10\" }"), "{lines:#?}");
            let now = lines.iter().position(|line| line.contains('┗'));
            assert_eq!(now, border, "the box stays where it is");
        }
    }
}

/// The help of a question scrolls under what is typed, which stays.
#[test]
fn all_the_help_of_a_question_can_be_read_on_a_small_terminal() {
    let last = "aws-ssm://dev/kurama-github/credential";
    for (width, height) in [(60, 20), (60, 16)] {
        let mut model = fixtures::add_provider_secret();
        assert!(!shows(&drawn(&model, width, height), last));
        for _ in 0..40 {
            model = tea_update(model, TuiMessage::Key(KeyCode::Down.into())).model;
        }
        let lines = drawn(&model, width, height);
        assert!(shows(&lines, last), "{lines:#?}");
        assert!(shows(&lines, "> op://Agent/kurama-gi▏"), "{lines:#?}");
        for _ in 0..40 {
            model = tea_update(model, TuiMessage::Key(KeyCode::Up.into())).model;
        }
        let lines = drawn(&model, width, height);
        assert!(shows(&lines, "Create a fine-grained"), "{lines:#?}");
    }
}

/// The input is under what is asked, so that a small terminal cuts the help
/// and never what is typed.
#[test]
fn the_input_stays_on_a_small_terminal() {
    let model = "xyz"
        .chars()
        .fold(fixtures::add_provider_secret(), |model, c| {
            tea_update(model, TuiMessage::Key(KeyEvent::from(KeyCode::Char(c)))).model
        });
    for (width, height) in [(80, 24), (60, 16), (40, 12)] {
        let lines = drawn(&model, width, height);
        assert!(shows(&lines, "xyz▏"), "{lines:#?}");
    }
}
