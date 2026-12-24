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

/// The roles start below what is asked, the search and a blank line.
const FIRST_ROLE: u16 = 3;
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
            ("Space", "mark"),
            ("Esc", "clear"),
            ("^C", "quit"),
            ("↑↓", "move"),
        ],
        Step::Pick => &[
            ("Enter", "continue"),
            ("Space", "mark"),
            ("type", "search"),
            ("Esc", "back"),
            ("^C", "quit"),
            ("↑↓", "move"),
        ],
        Step::Preview { .. } => &[("^S", "write it"), ("Esc", "back"), ("↑↓", "scroll")],
        Step::Failed(_) => &[("Enter", "try again"), ("Esc", "back")],
    }
}

/// Draw the dialog over the screen; says what a click on it selects.
pub fn render(frame: &mut Frame, dialog: &ConnectAws) -> ClickMap {
    let width = Modal::content_width_within(frame.area(), MAX_WIDTH);
    let question = |asks: &str, input, refusal: &Option<String>| {
        let mut head = refusal_lines(refusal.as_deref(), width);
        head.extend([Line::from(asks.to_owned()), input_line(input, width)]);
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
    let mut body = vec![
        Line::from(fit(
            "Which roles do you use? Space marks more than one.",
            width,
        )),
        input_line(&picker.search, width),
        Line::default(),
    ];
    if found.is_empty() {
        body.push(Line::styled("Nothing matches.", theme::hint()));
    }
    let rows = palette_rows(area.height);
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
    if let Some(failure) = &picker.failure {
        body.push(Line::styled(fit(failure, width), Tone::Danger.title()));
    }
    let modal = Modal {
        title: TITLE,
        tone: Tone::Info,
        body,
    };
    let text = modal.render_list(frame, area, MAX_WIDTH);
    let mut clicks = ClickMap::default();
    let rows = ListRows {
        area: below(text, FIRST_ROLE),
        rows: shown,
    };
    clicks.add_list(rows.area, rows);
    clicks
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
