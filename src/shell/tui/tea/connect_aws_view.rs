//! The dialog that connects AWS, drawn: a question with what helps to answer it, the roles to choose from, or the lines that go into ~/.aws/config.

use ratatui::Frame;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::add_provider_view::{
    Body, MAX_WIDTH, input_line, refusal_lines, render_failure, render_text, wrapped,
};
use super::connect_aws::{ConnectAws, REGION_HELP, START_URL_HELP, Step};
use super::role_picker::RolePicker;
use crate::shell::tui::clicks::{ClickMap, ListRows};
use crate::shell::tui::components::{Modal, fit, fit_middle};
use crate::shell::tui::layout::{below, first_shown, palette_rows};
use crate::shell::tui::theme::{self, Tone};

pub const TITLE: &str = "Connect AWS";

const ASKS_ROLES: &str = "Which roles do you use? Tab marks more than one.";
/// Width of an account's number, and the space before it.
const ID_WIDTH: usize = 14;

pub fn hints(dialog: &ConnectAws) -> &'static [(&'static str, &'static str)] {
    match dialog.step {
        Step::StartUrl { .. } => &[
            ("Enter", "continue"),
            ("Esc", "back"),
            ("^C", "quit"),
            ("↑↓", "scroll"),
        ],
        Step::Region { .. } => &[("Enter", "continue"), ("Esc", "back"), ("^C", "quit")],
        Step::SigningIn => &[("Esc", "cancel")],
        Step::ReadingRoles => &[("Esc", "stop")],
        Step::Pick if !dialog.picker.search.is_empty() => &[
            ("Enter", "continue"),
            ("Tab", "mark"),
            ("Esc", "clear"),
            ("^R", "log in again"),
            ("^C", "quit"),
            ("↑↓", "move"),
        ],
        Step::Pick => &[
            ("Enter", "continue"),
            ("Tab", "mark"),
            ("type", "search"),
            ("Esc", "back"),
            ("^R", "log in again"),
            ("^C", "quit"),
            ("↑↓", "move"),
        ],
        Step::Preview { .. } => &[
            ("^S", "write it"),
            ("Esc", "back"),
            ("^R", "log in again"),
            ("↑↓", "scroll"),
        ],
        Step::Failed(_) => &[("Enter", "try again"), ("Esc", "back")],
    }
}

/// Draw the dialog over the screen; says what a click on it selects.
pub fn render(frame: &mut Frame, dialog: &ConnectAws) -> ClickMap {
    let width = Modal::content_width_within(frame.area(), MAX_WIDTH);
    let question = |asks: &str, input, refusal: &Option<String>| {
        let mut head = refusal_lines(refusal.as_deref(), width);
        head.extend(wrapped(&[asks.to_owned()], width));
        head.push(input_line(input, width));
        head.push(Line::default());
        head
    };
    let help = |help: &str| help.lines().map(str::to_owned).collect::<Vec<_>>();
    let (head, lines, scroll) = match &dialog.step {
        Step::Failed(why) => {
            render_failure(frame, TITLE, why);
            return ClickMap::default();
        }
        Step::Pick => return render_picker(frame, &dialog.picker, width),
        Step::StartUrl { refusal, scroll } => {
            let asks = "What is the start URL of your company's IAM Identity Center?";
            let head = question(asks, &dialog.start_url, refusal);
            (head, help(START_URL_HELP), *scroll)
        }
        Step::Region { refusal } => {
            let asks = "Which region is this IAM Identity Center in?";
            let head = question(asks, &dialog.region, refusal);
            (head, help(REGION_HELP), 0)
        }
        Step::SigningIn => (vec!["Opening the browser…".into()], vec![], 0),
        Step::ReadingRoles => (vec!["Reading your accounts and roles…".into()], vec![], 0),
        Step::Preview { lines, scroll, .. } => (vec![], lines.clone(), *scroll),
    };
    let body = Body {
        head,
        text: wrapped(&lines, width),
        first: wrapped(&lines[..scroll], width).len(),
    };
    render_text(frame, TITLE.to_owned(), body)
}

fn render_picker(frame: &mut Frame, picker: &RolePicker, width: usize) -> ClickMap {
    let area = frame.area();
    let found = picker.found();
    let mut body = wrapped(&[ASKS_ROLES.to_owned()], width);
    body.extend([input_line(&picker.search, width), Line::default()]);
    let first_role = body.len();
    let failures = failure_lines(picker, width);
    if found.is_empty() {
        body.push(Line::styled("Nothing matches.", theme::hint()));
    }
    let extra = first_role + failures.len() - 3;
    let rows = palette_rows(area.height).saturating_sub(extra).max(1);
    let first = first_shown(picker.first, picker.selected, found.len(), rows);
    let shown = first..found.len().min(first + rows);
    let marker_width = theme::SELECTION_MARKER.width();
    let names = |index: usize| {
        let (role, marked) = found[index];
        let mark = if marked { "[x]" } else { "[ ]" };
        let name = format!("{mark} {} / {}", role.account.name, role.name);
        (name, &role.account.id)
    };
    let widest = shown.clone().map(|index| names(index).0.width()).max();
    let room = width.saturating_sub(marker_width + ID_WIDTH);
    let name_width = widest.unwrap_or_default().min(room);
    for index in shown.clone() {
        let (name, id) = names(index);
        let name = fit_middle(&name, name_width);
        let fill = " ".repeat(name_width.saturating_sub(name.width()));
        let id = format!("{id:>ID_WIDTH$}");
        body.push(if index == picker.selected {
            let line = format!("{}{name}{fill}{id}", theme::SELECTION_MARKER);
            Line::styled(line, theme::selection())
        } else {
            let marker = " ".repeat(marker_width);
            Line::from(vec![
                Span::raw(format!("{marker}{name}{fill}")),
                Span::styled(id, theme::hint()),
            ])
        });
    }
    body.push(Line::default());
    body.push(Line::styled(fit(&caption(picker), width), theme::hint()));
    body.extend(failures);
    let modal = Modal {
        title: TITLE,
        tone: Tone::Info,
        body,
    };
    let text = modal.render_list(frame, area, MAX_WIDTH);
    let mut clicks = ClickMap::default();
    let rows = ListRows {
        area: below(text, first_role as u16),
        rows: shown,
    };
    clicks.add_list(rows.area, rows);
    clicks
}

/// How many accounts are missing, and why, in two lines at most.
fn failure_lines(picker: &RolePicker, width: usize) -> Vec<Line<'static>> {
    let Some(why) = picker.failures.last() else {
        return vec![];
    };
    let missing = match picker.failures.len() {
        1 => "1 account".to_owned(),
        count => format!("{count} accounts"),
    };
    let told = format!("{missing} could not be read. Ctrl-R logs in again.");
    let mut lines = refusal_lines(Some(&told), width);
    let why = wrapped(&[fit(why, 2 * width)], width).into_iter();
    lines.extend(why.map(|line| line.style(theme::hint())));
    lines
}

fn caption(picker: &RolePicker) -> String {
    let mut caption = format!("{} of {} roles", picker.found().len(), picker.count());
    if picker.marked_count() > 0 {
        caption.push_str(&format!(" · {} marked", picker.marked_count()));
    }
    match picker.unread.len() {
        0 => {}
        1 => caption.push_str(" · still reading 1 account"),
        unread => caption.push_str(&format!(" · still reading {unread} accounts")),
    }
    caption
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::tea::update::{Screen, TuiModel};
    use crate::shell::tui::testing::connect_aws as fixtures;
    use crate::shell::tui::testing::{buffer_lines, render_frame};
    use crossterm::event::KeyCode;

    /// The words of the dialog, without its border.
    fn read(model: &TuiModel, width: u16, height: u16) -> String {
        let Screen::ConnectAws(dialog) = &model.screen else {
            panic!("{:?}", model.screen);
        };
        let drawn = render_frame(width, height, |frame| {
            render(frame, dialog);
        });
        let words = buffer_lines(&drawn).join(" ").replace('┃', " ");
        words.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn nothing_that_is_asked_or_failed_is_cut_on_a_narrow_terminal() {
        let missing = fixtures::press(fixtures::search(), KeyCode::Esc).model;
        for (model, text) in [
            (
                fixtures::start_url(),
                "What is the start URL of your company's IAM Identity Center? >",
            ),
            (fixtures::pick(), "Tab marks more than one. >"),
            (missing.clone(), "10 of 10 roles · 2 marked"),
            (
                missing,
                "2 accounts could not be read. Ctrl-R logs in again. IAM Identity",
            ),
        ] {
            for (width, height) in [(80, 24), (60, 24), (44, 24)] {
                let shown = read(&model, width, height);
                assert!(shown.contains(text), "{width}: {shown}");
            }
        }
    }
}
