//! The dialog that adds a provider, drawn: the question with its input on
//! top, so that no help below pushes it off a small terminal, or the text of
//! the preview.

use ratatui::Frame;
use ratatui::text::{Line, Span};

use super::add_provider::{AddProvider, Asked, Question, Step};
use crate::domain::types::preset::{Preset, ReferenceInput};
use crate::shell::tui::clicks::{ClickMap, Pane};
use crate::shell::tui::components::{Modal, wrap};
use crate::shell::tui::failure;
use crate::shell::tui::layout::dialog_rows;
use crate::shell::tui::theme::{self, Tone};

const MAX_WIDTH: u16 = 100;
const PROMPT: &str = "> ";
/// Starts a line that is something to type, here and in what the runtime
/// hands over.
const INDENT: &str = "  ";

pub fn title(dialog: &AddProvider) -> String {
    format!("Add {}", dialog.preset.id)
}

pub fn tone(dialog: &AddProvider) -> Tone {
    match dialog.step {
        Step::Failed(_) => Tone::Danger,
        _ => Tone::Info,
    }
}

pub fn hints(dialog: &AddProvider) -> &'static [(&'static str, &'static str)] {
    match dialog.step {
        Step::Reading => &[("Esc", "cancel")],
        Step::Ask(_) => &[("Enter", "continue"), ("Esc", "back"), ("^C", "quit")],
        Step::Preview { .. } => &[("^S", "write it"), ("Esc", "back"), ("↑↓", "scroll")],
        Step::Failed(_) => &[("Enter", "try again"), ("Esc", "back")],
    }
}

/// Draw the dialog over the screen; says where the wheel scrolls it.
pub fn render(frame: &mut Frame, dialog: &AddProvider) -> ClickMap {
    let area = frame.area();
    let mut clicks = ClickMap::default();
    if let Step::Failed(why) = &dialog.step {
        let modal = Modal {
            title: &title(dialog),
            tone: tone(dialog),
            body: failure::body(why),
        };
        modal.render(frame, area);
        return clicks;
    }
    let width = Modal::content_width_within(area, MAX_WIDTH);
    let rows = dialog_rows(area.height);
    let (body, first) = body(dialog, width, rows);
    let count = body.len();
    let mut shown: Vec<Line> = body.into_iter().skip(first).take(rows).collect();
    let mut title = title(dialog);
    if count > rows {
        let last = first + shown.len();
        title.push_str(&format!("  {}-{last}/{count}", first + 1));
        // The box keeps its height while it scrolls.
        shown.resize(rows, Line::default());
    }
    let modal = Modal {
        title: &title,
        tone: tone(dialog),
        body: shown,
    };
    clicks.add_pane(modal.render_list(frame, area, MAX_WIDTH), Pane::Detail);
    clicks
}

/// Every line of the dialog, and the first one to show.
pub(super) fn body(dialog: &AddProvider, width: usize, rows: usize) -> (Vec<Line<'static>>, usize) {
    match &dialog.step {
        Step::Reading => (vec![Line::from("Reading the configuration…")], 0),
        Step::Ask(question) => (question_body(dialog.preset, question, width), 0),
        Step::Preview { lines, scroll } => {
            let before = wrapped(&lines[..*scroll], width).len();
            let body = wrapped(lines, width);
            let first = if body.len() > rows { before } else { 0 };
            (body, first)
        }
        Step::Failed(_) => (Vec::new(), 0),
    }
}

fn question_body(preset: &Preset, question: &Question, width: usize) -> Vec<Line<'static>> {
    let another = |name| format!("Pick another name for this credential, such as {name}-work");
    let asks = match question.asked {
        Asked::Input(input) => match &input.secret {
            Some(ReferenceInput { noun, .. }) => {
                format!("Where is the {noun} kept? Type a reference to it, not the {noun}.")
            }
            None => format!("{}: {}", input.key, input.help),
        },
        Asked::ApiName => another(preset.api.name),
        Asked::AuthName => another(preset.auth.name),
    };
    let mut input = question.input.line(width.saturating_sub(PROMPT.len()));
    input.spans.insert(0, Span::styled(PROMPT, theme::key()));
    let mut body = Vec::new();
    if let Some(refusal) = &question.refusal {
        let lines = wrap(refusal, width).into_iter();
        body.extend(lines.map(|line| Line::styled(line, Tone::Danger.title())));
    }
    // Why an input was refused says what to type.
    if question.refusal.is_none() || !matches!(question.asked, Asked::Input(_)) {
        body.extend(wrapped(&[asks], width));
    }
    body.push(input);
    if !question.help.is_empty() {
        body.push(Line::default());
        body.extend(wrapped(&question.help, width));
    }
    body
}

/// `lines` broken at `width` columns.
fn wrapped(lines: &[String], width: usize) -> Vec<Line<'static>> {
    let broken = |line: &String| -> Vec<Line<'static>> {
        match line.strip_prefix(INDENT) {
            Some(typed) => wrap(typed, width.saturating_sub(INDENT.len()))
                .into_iter()
                .map(|part| Line::styled(format!("{INDENT}{part}"), theme::key()))
                .collect(),
            None => wrap(line, width).into_iter().map(Line::from).collect(),
        }
    };
    lines.iter().flat_map(broken).collect()
}

#[cfg(test)]
#[path = "add_provider_view_tests.rs"]
mod tests;
