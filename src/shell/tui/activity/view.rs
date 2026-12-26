//! Pure rendering of the activity monitor: the calls the audit log recorded, newest first, colored by how they ended, and the selected call's details with the command that makes it again.
//!
//! Regions come from `layout` (the home screen's: the list, and the detail
//! pane from 100 columns on; a compact terminal shows the side that has the
//! keys), widgets from `components`, colors from `theme`. Every text an
//! entry holds is drawn with its control characters escaped.

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::Span;
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use unicode_width::UnicodeWidthStr;

use super::update::{ActivityModel, Focus, rerun_command};
use crate::domain::functions::audit::{
    caller_text, duration_text, outcome, outcome_text, request_text, unreadable_text,
};
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::audit::{AuditEntry, Decision};
use crate::shell::tui::clicks::{ClickMap, ListRows};
use crate::shell::tui::components::{Header, KeyHints, KeyValues, fit, panel};
use crate::shell::tui::layout::{below, first_shown, home_layout};
use crate::shell::tui::theme;

pub const APP_TITLE: &str = "鞍馬 kurama audit";
const LOG: &str = "~/.local/state/kurama/audit.jsonl";
const LIST_TITLE: &str = "Calls";
const DETAIL_TITLE: &str = "Call";
const LABEL_WIDTH: usize = 10;

/// Column widths: `HH:MM:SS` (UTC, as `kurama audit` prints it), `exec`,
/// `interrupted`, `999ms`.
const TIME_WIDTH: u16 = 8;
const COMMAND_WIDTH: u16 = 4;
const STATUS_WIDTH: u16 = 11;
const DURATION_WIDTH: u16 = 6;
/// The target column is as wide as the longest target, at most this and at
/// most half of what the fixed columns leave; the request gets the rest.
const TARGET_MAX_WIDTH: u16 = 16;
const COLUMNS: [&str; 6] = ["UTC", "CMD", "TARGET", "REQUEST", "STATUS", "TOOK"];

const LIST_HINTS: [(&str, &str); 5] = [
    ("↑↓", "move"),
    ("/", "search"),
    ("y", "copy command"),
    ("Enter", "details"),
    ("q", "quit"),
];
const SEARCH_HINTS: [(&str, &str); 3] = [("type", "search"), ("Enter", "keep"), ("Esc", "clear")];
const NARROWED_HINTS: [(&str, &str); 6] = [
    ("Esc", "clear search"),
    ("↑↓", "move"),
    ("/", "search"),
    ("y", "copy command"),
    ("Enter", "details"),
    ("q", "quit"),
];
const NOTHING_FOUND_HINTS: [(&str, &str); 3] =
    [("Esc", "clear search"), ("/", "search"), ("q", "quit")];
const DETAIL_HINTS: [(&str, &str); 4] = [
    ("Esc", "list"),
    ("y", "copy command"),
    ("↑↓", "move"),
    ("q", "quit"),
];
const EMPTY_HINTS: [(&str, &str); 1] = [("q", "quit")];

/// Draw the model; says what a click on the frame selects.
pub fn render(frame: &mut Frame, model: &ActivityModel) -> ClickMap {
    let mut clicks = ClickMap::default();
    let layout = home_layout(frame.area());
    let subtitle = match (&model.notice, &model.read_error) {
        (Some(notice), _) => safe_text(notice),
        (None, Some(error)) => safe_text(&format!("the audit log could not be read: {error}")),
        (None, None) => {
            unreadable_text(model.unreadable).unwrap_or_else(|| format!("watching {LOG}"))
        }
    };
    frame.render_widget(Header::new(APP_TITLE, subtitle), layout.header);
    match layout.detail {
        Some(detail) => {
            clicks.add_list(layout.list, render_list(frame, layout.list, model));
            render_detail(frame, detail, model);
        }
        None => match model.focus {
            Focus::List => clicks.add_list(layout.list, render_list(frame, layout.list, model)),
            Focus::Detail => render_detail(frame, layout.list, model),
        },
    }
    frame.render_widget(KeyHints::new(hints(model)), layout.footer);
    clicks
}

/// Key hints for the current state, most important first.
pub fn hints(model: &ActivityModel) -> &'static [(&'static str, &'static str)] {
    match model.focus {
        _ if model.searching => &SEARCH_HINTS,
        _ if model.entries.is_empty() => &EMPTY_HINTS,
        _ if model.shown.is_empty() => &NOTHING_FOUND_HINTS,
        Focus::Detail => &DETAIL_HINTS,
        Focus::List if model.search.is_empty() => &LIST_HINTS,
        Focus::List => &NARROWED_HINTS,
    }
}

/// The day of the oldest entry: the log keeps the last ones only.
fn first_day(model: &ActivityModel) -> Option<String> {
    let oldest = model.entries.last()?.time.utc_seconds();
    Some(oldest.split('T').next()?.to_owned())
}

fn list_title(model: &ActivityModel, width: usize) -> String {
    let count = model.entries.len();
    if model.searching || !model.search.is_empty() {
        let found = format!("{LIST_TITLE} {}/{count}  /", model.shown.len());
        return model.search.title(&found, model.searching, width);
    }
    match first_day(model) {
        Some(day) => format!("{LIST_TITLE} ({count}) since {day}"),
        None => format!("{LIST_TITLE} ({count})"),
    }
}

fn render_list(frame: &mut Frame, area: Rect, model: &ActivityModel) -> ListRows {
    let title = list_title(model, area.width as usize);
    let block = panel(&title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let message = match (&model.read_error, model.loaded, model.entries.is_empty()) {
        (Some(error), _, true) => Some(format!("The audit log could not be read: {error}")),
        (None, false, _) => Some("Reading the audit log…".to_owned()),
        (_, true, false) if model.shown.is_empty() => Some(format!(
            "No recorded call has every word. Esc clears the search. The log starts on {}, and of the calls you make yourself it has only diagnose unless [audit] enabled = true.",
            first_day(model).unwrap_or_default(),
        )),
        (None, true, true) if model.unreadable > 0 => Some(
            "No line of the audit log could be read, so it does not tell which calls were made."
                .to_owned(),
        ),
        (None, true, true) => Some(
            "Nothing recorded yet. An agent's run that uses a connection is recorded, and every run with [audit] enabled = true; it appears here as it ends."
                .to_owned(),
        ),
        _ => None,
    };
    if let Some(message) = message {
        frame.render_widget(
            Paragraph::new(Span::styled(safe_text(&message), theme::hint()))
                .wrap(Wrap { trim: true }),
            inner,
        );
        return ListRows::default();
    }
    let marker = theme::SELECTION_MARKER.width() as u16;
    let fixed = marker + TIME_WIDTH + COMMAND_WIDTH + STATUS_WIDTH + DURATION_WIDTH + 5;
    let shown = || model.shown.iter().map(|index| &model.entries[*index]);
    let longest_target = shown()
        .map(|entry| safe_text(&entry.target).width() as u16)
        .chain([COLUMNS[2].width() as u16])
        .max()
        .unwrap_or_default();
    let target_width = longest_target
        .min(TARGET_MAX_WIDTH)
        .min(inner.width.saturating_sub(fixed) / 2);
    let request_width = inner.width.saturating_sub(fixed + target_width);
    let rows = shown().map(|entry| {
        let cells = [
            entry.time.clock_time(),
            safe_text(&entry.command),
            fit(&safe_text(&entry.target), target_width as usize),
            fit(&safe_text(&request_text(entry)), request_width as usize),
            outcome_text(entry),
            duration_text(entry.duration_ms),
        ];
        Row::new(cells.map(Cell::from)).style(theme::outcome_style(outcome(entry)))
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(TIME_WIDTH),
            Constraint::Length(COMMAND_WIDTH),
            Constraint::Length(target_width),
            Constraint::Min(request_width),
            Constraint::Length(STATUS_WIDTH),
            Constraint::Length(DURATION_WIDTH),
        ],
    )
    .header(Row::new(COLUMNS).style(theme::table_header()))
    .row_highlight_style(theme::selection())
    .highlight_symbol(theme::SELECTION_MARKER);
    let rows = below(inner, 1);
    let count = model.shown.len();
    let first = first_shown(model.first, model.selected, count, rows.height as usize);
    let mut state = TableState::default()
        .with_offset(first)
        .with_selected(model.selected);
    frame.render_stateful_widget(table, inner, &mut state);
    ListRows {
        area: rows,
        rows: first..count,
    }
}

fn render_detail(frame: &mut Frame, area: Rect, model: &ActivityModel) {
    let Some(entry) = model.selected_entry() else {
        let block = panel(DETAIL_TITLE);
        frame.render_widget(block, area);
        return;
    };
    KeyValues {
        title: DETAIL_TITLE,
        label_width: LABEL_WIDTH,
        entries: detail_entries(entry, model.client_of(entry)),
    }
    .render(frame, area);
}

fn detail_entries<'a>(entry: &AuditEntry, client: Option<&str>) -> Vec<(String, Span<'a>)> {
    let optional = |value: Option<String>| match value {
        Some(value) => Span::raw(safe_text(&value)),
        None => Span::styled(theme::NONE_TEXT, theme::absent()),
    };
    let rerun = rerun_command(entry);
    let mut entries = vec![
        ("Time".into(), Span::raw(entry.time.utc_millis())),
        ("By".into(), Span::raw(caller_text(entry))),
        ("Command".into(), Span::raw(safe_text(&entry.command))),
        ("Target".into(), Span::raw(safe_text(&entry.target))),
        ("Request".into(), Span::raw(safe_text(&request_text(entry)))),
        (
            "Status".into(),
            Span::styled(outcome_text(entry), theme::outcome_style(outcome(entry))),
        ),
        (
            "Exit code".into(),
            optional(entry.exit_code.map(|code| code.to_string())),
        ),
        ("Error".into(), optional(entry.error_code.clone())),
        ("Took".into(), Span::raw(duration_text(entry.duration_ms))),
        ("Run again".into(), optional(rerun)),
    ];
    if let Some(answer) = entry.approval {
        entries.push(("Asked".into(), Span::raw(answer.reason())));
    }
    if let Some(id) = &entry.call_id {
        let call = match client {
            Some(client) => format!("{id} of client {client}"),
            None => id.clone(),
        };
        entries.push(("MCP call".into(), optional(Some(call))));
    }
    if let Some(decision) = entry.decision.filter(|_| entry.command == "mcp") {
        let meaning = match decision {
            Decision::Allow => {
                "let through; the entry of its command, if it has one, says how it ended"
            }
            Decision::Deny => "refused; nothing ran",
            Decision::Interrupted => "let through; its command did not start or did not end",
        };
        entries.push(("Meaning".into(), Span::raw(meaning)));
    }
    entries
}
