//! The help of a screen: the box that lists its keys, the keys that open it,
//! and those that close it and any other box that only shows something.

use crossterm::event::KeyCode;
use ratatui::text::{Line, Span};

use super::Modal;
use crate::shell::tui::theme::{self, Tone};

/// What every screen has in common. The key that hands a drag back to the
/// terminal is the terminal's choice.
const COMMON_ROWS: [(&str, &str); 3] = [
    ("q or Ctrl-C", "quit; q closes a box, Ctrl-C always quits"),
    ("wheel, click", "move, select ([tui] mouse = false: off)"),
    ("Shift-drag", "select text (iTerm2 Option, Terminal Fn)"),
];

/// The help that lists the keys of `rows`, then what is the same everywhere.
pub fn help(rows: &[(&str, &str)]) -> Modal<'static> {
    Modal {
        title: "Help",
        tone: Tone::Info,
        body: rows
            .iter()
            .chain(&COMMON_ROWS)
            .map(|(key, action)| {
                Line::from(vec![
                    Span::styled(format!("{key:<13}"), theme::key()),
                    Span::raw((*action).to_owned()),
                ])
            })
            .collect(),
    }
}

/// Whether the key opens the help where nothing is typed; `F1` does where
/// something is.
pub fn opens_help(key: KeyCode) -> bool {
    matches!(key, KeyCode::Char('?') | KeyCode::F(1))
}

/// Whether the key closes a box that only shows something: the help, an error,
/// a cell. `q` does not quit from there: what was being typed under the box
/// would be lost.
pub fn closes_box(key: KeyCode) -> bool {
    matches!(key, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) || opens_help(key)
}
