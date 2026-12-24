//! The dialog that connects a provider, drawn: the question with its input on
//! top, where it stays while a small terminal scrolls the help below it, or the
//! text of the preview.

use ratatui::Frame;
use ratatui::text::{Line, Span};

use super::add_provider::{AddProvider, Asked, Question, Step};
use crate::domain::types::preset::{Preset, ReferenceInput};
use crate::shell::tui::clicks::{ClickMap, Pane};
use crate::shell::tui::components::{LineInput, Modal, wrap};
use crate::shell::tui::failure;
use crate::shell::tui::layout::dialog_rows;
use crate::shell::tui::theme::{self, Tone};

pub(super) const MAX_WIDTH: u16 = 100;
pub(super) const PROMPT: &str = "> ";
/// Starts a line that is something to type, here and in what the runtime
/// hands over.
const INDENT: &str = "  ";

pub fn title(dialog: &AddProvider) -> String {
    format!("Connect {}", dialog.preset.id)
}

pub fn hints(dialog: &AddProvider) -> &'static [(&'static str, &'static str)] {
    match dialog.step {
        Step::Reading => &[("Esc", "cancel")],
        Step::Ask(_) => &[
            ("Enter", "continue"),
            ("Esc", "back"),
            ("^C", "quit"),
            ("↑↓", "scroll"),
        ],
        Step::Preview { trying: true, .. } => &[("Esc", "stop")],
        Step::Preview {
            tries_at: Some(_), ..
        } => &[
            ("^S", "try the key, then write"),
            ("Esc", "back"),
            ("↑↓", "scroll"),
        ],
        Step::Preview { tries_at: None, .. } => {
            &[("^S", "write it"), ("Esc", "back"), ("↑↓", "scroll")]
        }
        Step::Failed(_) => &[("Enter", "try again"), ("Esc", "back")],
    }
}

/// Draw the dialog over the screen; says where the wheel scrolls it.
pub fn render(frame: &mut Frame, dialog: &AddProvider) -> ClickMap {
    let title = title(dialog);
    if let Step::Failed(why) = &dialog.step {
        render_failure(frame, &title, why);
        return ClickMap::default();
    }
    let width = Modal::content_width_within(frame.area(), MAX_WIDTH);
    render_text(frame, title, body(dialog, width))
}

/// Why a dialog wrote nothing.
pub(super) fn render_failure(frame: &mut Frame, title: &str, why: &str) {
    let modal = Modal {
        title,
        tone: Tone::Danger,
        body: failure::body(why),
    };
    modal.render(frame, frame.area());
}

/// Draw a dialog of text, as much of it as fits; says where the wheel scrolls
/// it.
pub(super) fn render_text(frame: &mut Frame, mut title: String, body: Body) -> ClickMap {
    let area = frame.area();
    let mut clicks = ClickMap::default();
    let rows = dialog_rows(area.height);
    let Body {
        head: mut shown,
        text,
        first,
    } = body;
    let rows = rows.saturating_sub(shown.len()).max(1);
    let count = text.len();
    if count <= rows {
        shown.extend(text);
    } else {
        let height = shown.len() + rows;
        let last = count.min(first + rows);
        title.push_str(&format!("  {}-{last}/{count}", first + 1));
        shown.extend(text.into_iter().skip(first).take(rows));
        // The box keeps its height while it scrolls.
        shown.resize(height, Line::default());
    }
    let modal = Modal {
        title: &title,
        tone: Tone::Info,
        body: shown,
    };
    clicks.add_pane(modal.render_list(frame, area, MAX_WIDTH), Pane::Detail);
    clicks
}

/// The lines of the dialog.
#[derive(Default)]
pub(super) struct Body {
    /// Always on top.
    pub head: Vec<Line<'static>>,
    pub text: Vec<Line<'static>>,
    /// The first line of `text` to show when not all of it fits.
    pub first: usize,
}

pub(super) fn body(dialog: &AddProvider, width: usize) -> Body {
    let (head, lines, scroll) = match &dialog.step {
        Step::Reading => (
            vec![Line::from("Reading the configuration…")],
            &Vec::new(),
            0,
        ),
        Step::Ask(question) => {
            let head = question_head(dialog.preset, question, width);
            (head, &question.help, question.scroll)
        }
        Step::Preview {
            lines,
            scroll,
            tries_at,
            trying,
        } => {
            let host = tries_at.as_ref().filter(|_| *trying);
            let waits = host.map(|host| Line::from(format!("Waiting for {host}…")));
            (waits.into_iter().collect(), lines, *scroll)
        }
        Step::Failed(_) => return Body::default(),
    };
    Body {
        head,
        text: wrapped(lines, width),
        first: wrapped(&lines[..scroll], width).len(),
    }
}

/// What is asked, and the line to type on.
fn question_head(preset: &Preset, question: &Question, width: usize) -> Vec<Line<'static>> {
    let another = |name| format!("Pick another name for this credential, such as {name}-work");
    let asks = match question.asked {
        Asked::Input(input) => match (&input.secret, question.kept_in) {
            (Some(ReferenceInput { noun, .. }), Some(store)) => format!(
                "Paste the {noun}. It is kept in the {store}, and config.toml only names it."
            ),
            (Some(ReferenceInput { noun, .. }), None) => {
                format!("Where is the {noun} kept? Type a reference to it, not the {noun}.")
            }
            (None, _) => format!("{}: {}", input.key, input.help),
        },
        Asked::ApiName => another(preset.api.name),
        Asked::AuthName => another(preset.auth.name),
    };
    let input = match question.is_hidden() {
        true => input_line(&question.input.as_dots(), width),
        false => input_line(&question.input, width),
    };
    let mut body = refusal_lines(question.refusal.as_deref(), width);
    // Why an input was refused says what to type; a refused key does not.
    let says_what = matches!(question.asked, Asked::Input(_)) && question.kept_in.is_none();
    if question.refusal.is_none() || !says_what {
        body.extend(wrapped(&[asks], width));
    }
    body.push(input);
    if !question.help.is_empty() {
        body.push(Line::default());
    }
    body
}

/// The line to type on.
pub(super) fn input_line(input: &LineInput, width: usize) -> Line<'static> {
    let mut line = input.line(width.saturating_sub(PROMPT.len()));
    line.spans.insert(0, Span::styled(PROMPT, theme::key()));
    line
}

/// Why the answer before was not taken.
pub(super) fn refusal_lines(refusal: Option<&str>, width: usize) -> Vec<Line<'static>> {
    let lines = wrap(refusal.unwrap_or_default(), width).into_iter();
    let danger = |line| Line::styled(line, Tone::Danger.title());
    refusal
        .map(|_| lines.map(danger).collect())
        .unwrap_or_default()
}

/// `lines` broken at `width` columns.
pub(super) fn wrapped(lines: &[String], width: usize) -> Vec<Line<'static>> {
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
