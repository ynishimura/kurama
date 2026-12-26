//! Pure rendering of the S3 explorer.
//!
//! The header names the connection, the profile and where the list is; the
//! list shows the buckets, a level or a search, with one status line under
//! it that says how far the rows go and how they ended; the detail pane
//! shows the preview or the selected row (on terminals at least 100 columns
//! wide; a compact one shows the side that has the keys). The search form,
//! the `kurama data` request, help and errors are modals. Regions come from
//! `layout`, widgets from `components`, colors from `theme`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use super::model::{
    End, Focus, Form, KeyReader, LocationForm, Row, S3Modal, S3Model, SearchForm, View,
    listing_status, location_uri,
};
use crate::domain::functions::s3_handoff::handoff_command;
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::s3_browse::S3Source;
use crate::shell::tui::clicks::{ClickMap, ListRows, Pane};
use crate::shell::tui::components::{
    Badge, Header, KeyHints, KeyValues, Modal, TextView, fit, help, panel,
};
use crate::shell::tui::failure;
use crate::shell::tui::layout::{first_shown, home_layout};
use crate::shell::tui::theme::{self, Tone};

pub const APP_TITLE: &str = "鞍馬 kurama s3";
pub const READ_ONLY_BADGE: &str = "READ ONLY";
const LABEL_WIDTH: usize = 12;

// Priority order: a narrow terminal drops the last hints first.
const LIST_HINTS: [(&str, &str); 10] = [
    ("↑↓", "move"),
    ("Enter", "open"),
    ("←", "up"),
    ("/", "filter"),
    ("b", "go to"),
    ("s", "key search"),
    ("q", "quit"),
    ("g", "content search"),
    ("d", "as data"),
    ("?", "help"),
];
const UNLISTED_HINTS: [(&str, &str); 4] = [
    ("Enter", "list again"),
    ("b", "go to"),
    ("q", "quit"),
    ("?", "help"),
];
const PREVIEW_HINTS: [(&str, &str); 6] = [
    ("↑↓", "scroll"),
    ("n", "next range"),
    ("d", "as data"),
    ("Esc", "list"),
    ("q", "quit"),
    ("?", "help"),
];
const FILTER_HINTS: [(&str, &str); 3] = [("type", "filter"), ("Enter", "keep"), ("Esc", "clear")];
const FORM_HINTS: [(&str, &str); 3] = [("Enter", "start"), ("Tab", "field"), ("Esc", "cancel")];
const LOCATION_HINTS: [(&str, &str); 2] = [("Enter", "open"), ("Esc", "cancel")];
const RUNNING_HINTS: [(&str, &str); 4] = [
    ("Esc", "stop"),
    ("↑↓", "move"),
    ("q", "quit"),
    ("?", "help"),
];
const HANDOFF_HINTS: [(&str, &str); 2] = [("y", "copy command"), ("Esc", "close")];
const MODAL_HINTS: [(&str, &str); 1] = [("Esc", "close")];

/// Draw the model; says what a click on the frame selects.
pub fn render(frame: &mut Frame, model: &S3Model) -> ClickMap {
    let mut clicks = ClickMap::default();
    let layout = home_layout(frame.area());
    frame.render_widget(header(model), layout.header);
    match layout.detail {
        Some(detail) => {
            clicks.add_list(layout.list, render_list(frame, layout.list, model));
            render_detail(frame, detail, model, &mut clicks);
        }
        None => match model.focus {
            Focus::List => clicks.add_list(layout.list, render_list(frame, layout.list, model)),
            Focus::Preview => render_detail(frame, layout.list, model, &mut clicks),
        },
    }
    frame.render_widget(KeyHints::new(hints(model)), layout.footer);
    if let Some(modal) = modal(model, frame.area()) {
        modal.render(frame, frame.area());
        return ClickMap::default();
    }
    clicks
}

/// Key hints for the current state, most important first.
pub fn hints(model: &S3Model) -> &'static [(&'static str, &'static str)] {
    match model.key_reader() {
        KeyReader::Modal(S3Modal::Handoff(_)) => &HANDOFF_HINTS,
        KeyReader::Modal(_) => &MODAL_HINTS,
        KeyReader::Form(Form::Search(_)) => &FORM_HINTS,
        KeyReader::Form(Form::Location(_)) => &LOCATION_HINTS,
        KeyReader::Filter => &FILTER_HINTS,
        KeyReader::Pane(_) if model.running.is_some() => &RUNNING_HINTS,
        KeyReader::Pane(Focus::List) if model.listing.is_unlisted() => &UNLISTED_HINTS,
        KeyReader::Pane(Focus::List) => &LIST_HINTS,
        KeyReader::Pane(Focus::Preview) => &PREVIEW_HINTS,
    }
}

fn header(model: &S3Model) -> Header<'_> {
    let summary = &model.summary;
    let subtitle = model.notice.clone().unwrap_or_else(|| {
        let at = match &model.listing.location {
            Some(location) => safe_text(&location_uri(location)),
            None => "buckets".to_owned(),
        };
        let section = match &summary.source {
            S3Source::Section(name) => format!("{name}  "),
            S3Source::Profile(_) => String::new(),
        };
        format!("{section}{}  {}  {at}", summary.aws_profile, model.region())
    });
    Header::new(APP_TITLE, subtitle).badges([Badge {
        label: READ_ONLY_BADGE,
        on: true,
    }])
}

/// Why no row is shown, and the key that goes on from there. Only a list that
/// was read to its end says that there is nothing.
fn why_empty(model: &S3Model) -> String {
    let listing = &model.listing;
    let Some(end) = &listing.end else {
        return String::new();
    };
    if *end != End::Failed && !model.filter.is_empty() {
        return format!(
            "Nothing here matches \"{}\". Esc clears the filter.",
            safe_text(model.filter.as_str())
        );
    }
    let is_whole = matches!(end, End::Complete | End::More);
    match &listing.view {
        View::Buckets if *end == End::Failed => {
            "S3 answered with an error. Enter asks again, b goes to a bucket by its name."
        }
        View::Level if *end == End::Failed => {
            "S3 answered with an error. Enter asks again, ← goes up a level, b to a named one."
        }
        _ if *end == End::Failed => {
            "S3 answered with an error. ← goes up a level, b to a named one."
        }
        View::Buckets if is_whole => "No bucket was listed. b goes to one by name.",
        View::Buckets => {
            "The buckets were not listed. Enter lists them, b goes to one by its name."
        }
        View::Level if is_whole => "Nothing under this prefix.",
        View::Level => "The prefix was not listed. Enter lists it, ← goes up a level.",
        View::KeySearch(_) if is_whole => "No key under the prefix contains the text.",
        View::KeySearch(_) => {
            "No key read so far contains the text; more may exist. s searches again."
        }
        View::ContentSearch(_) if is_whole => "No line read contains the text.",
        View::ContentSearch(_) => {
            "No line read so far contains the text; more may exist. g searches again."
        }
    }
    .to_owned()
}

/// The list's title: what it is -- a level, a key search, a content search
/// -- and the local filter, each written differently.
fn list_title(model: &S3Model, width: usize) -> String {
    let listing = &model.listing;
    let what = match &listing.view {
        View::Buckets => "Buckets".to_owned(),
        View::Level => "List".to_owned(),
        View::KeySearch(text) => format!("Key search \"{}\"", safe_text(text)),
        View::ContentSearch(text) => format!("Content search \"{}\"", safe_text(text)),
    };
    let total = listing.rows.len();
    let more = if listing.end == Some(End::More) {
        "+"
    } else {
        ""
    };
    if model.filtering || !model.filter.is_empty() {
        let found = format!("{what} {}/{total}{more}  filter /", model.filtered.len());
        model.filter.title(&found, model.filtering, width)
    } else {
        fit(&format!("{what} ({total}{more})"), width.saturating_sub(4))
    }
}

fn render_list(frame: &mut Frame, area: Rect, model: &S3Model) -> ListRows {
    let title = list_title(model, area.width as usize);
    let block = panel(&title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [body, status_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    frame.render_widget(
        Paragraph::new(status_line(model, status_area.width as usize)),
        status_area,
    );
    if model.filtered.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(why_empty(model), theme::hint())).wrap(Wrap { trim: true }),
            body,
        );
        return ListRows::default();
    }
    let height = body.height as usize;
    let first = first_shown(model.first, model.selected, model.filtered.len(), height);
    let marker = theme::SELECTION_MARKER.width();
    let width = (body.width as usize).saturating_sub(marker);
    let prefix = model
        .listing
        .location
        .as_ref()
        .map_or("", |location| location.prefix.as_str());
    let lines: Vec<Line> = model
        .filtered
        .iter()
        .enumerate()
        .skip(first)
        .take(height)
        .filter_map(|(position, index)| {
            let row = model.listing.rows.get(*index)?;
            let text = row_text(row, prefix, width);
            Some(if position == model.selected {
                Line::from(vec![
                    Span::styled(theme::SELECTION_MARKER, theme::selection()),
                    Span::styled(
                        format!("{text}{}", " ".repeat(width.saturating_sub(text.width()))),
                        theme::selection(),
                    ),
                ])
            } else {
                Line::from(vec![Span::raw(" ".repeat(marker)), Span::raw(text)])
            })
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), body);
    ListRows {
        area: body,
        rows: first..model.filtered.len(),
    }
}

/// One row, cut to `width`: a name relative to the level, and what matters
/// about it on the right.
fn row_text(row: &Row, prefix: &str, width: usize) -> String {
    // A prefix can end inside a name, or be the whole key.
    let level = &prefix[..prefix.rfind('/').map_or(0, |at| at + 1)];
    let relative = |name: &str| safe_text(name.strip_prefix(level).unwrap_or(name));
    let (name, right) = match row {
        Row::Bucket(bucket) => (
            safe_text(&bucket.name),
            bucket.region.clone().unwrap_or_default(),
        ),
        Row::Prefix(name) => (relative(name), String::new()),
        Row::Object(object) => (relative(&object.key), format!("{}", object.size)),
        Row::Match(found) => (
            format!("{}:{}", relative(&found.key), found.line),
            safe_text(&found.excerpt),
        ),
    };
    if matches!(row, Row::Match(_)) {
        return fit(&format!("{name}  {right}"), width);
    }
    let right_width = right.width();
    if right_width == 0 || width < right_width + 8 {
        return fit(&name, width);
    }
    let name = fit(&name, width - right_width - 2);
    let gap = width - name.width() - right_width;
    format!("{name}{}{right}", " ".repeat(gap))
}

/// The line under the list: the running request, or how far the rows go
/// and how they ended.
fn status_line(model: &S3Model, width: usize) -> Line<'static> {
    if let Some(running) = &model.running {
        let text = if running.stopping {
            format!("stopping… {} s", running.elapsed_secs)
        } else {
            let so_far = match running.ask {
                super::effects::S3Ask::Preview { .. } => String::new(),
                _ => format!("  {}", listing_status(&model.listing)),
            };
            let esc = match model.key_reader() {
                KeyReader::Pane(_) => "  Esc stops it",
                _ => "",
            };
            format!(
                "{}… {} s{esc}{so_far}",
                running.ask.label(),
                running.elapsed_secs
            )
        };
        return Line::from(Span::styled(fit(&text, width), Tone::Info.style()));
    }
    let style = match model.listing.end {
        Some(End::Bound(_) | End::Stopped | End::Failed) => Tone::Warning.style(),
        _ => theme::hint(),
    };
    Line::from(Span::styled(
        fit(&listing_status(&model.listing), width),
        style,
    ))
}

fn render_detail(frame: &mut Frame, area: Rect, model: &S3Model, clicks: &mut ClickMap) {
    if let Some(preview) = &model.preview {
        clicks.add_pane(area, Pane::Detail);
        let object = preview.result.object.as_ref();
        let mut lines: Vec<String> = Vec::new();
        let mut field = |label: &str, value: String| {
            lines.push(format!("{label:<LABEL_WIDTH$}{value}"));
        };
        field("Key", safe_text(&preview.key));
        if let Some(object) = object {
            field("Size", format!("{} bytes", object.size));
            field(
                "Type",
                object
                    .content_type
                    .as_deref()
                    .map_or_else(|| theme::NONE_TEXT.to_owned(), safe_text),
            );
            field(
                "ETag",
                object
                    .etag
                    .as_deref()
                    .map_or_else(|| theme::NONE_TEXT.to_owned(), safe_text),
            );
            field("Class", safe_text(&object.storage_class));
        }
        if let Some(read) = &preview.result.preview {
            let mut range = format!(
                "bytes {}-{} ({})",
                read.range_start, read.range_end, read.encoding
            );
            match (read.next_offset, preview.result.stop_reason) {
                (Some(next), _) => range.push_str(&format!("; n reads from {next}")),
                (None, Some(reason)) => {
                    range.push_str(&format!("; stopped at {}", super::model::stop_name(reason)))
                }
                (None, None) => range.push_str("; the whole object"),
            }
            field("Range", range);
        }
        lines.push(String::new());
        let style = if model.focus == Focus::Preview {
            Tone::Info.title()
        } else {
            theme::panel_title()
        };
        TextView {
            title: "Preview",
            title_style: style,
            head: &lines,
            lines: &preview.lines,
            scroll: preview.scroll,
            selected: None,
        }
        .render(frame, area);
        return;
    }
    let entries: Vec<(String, Span)> = match model.selected_row() {
        None => Vec::new(),
        Some(row) => row_details(row)
            .into_iter()
            .map(|(label, value)| (label.to_owned(), Span::raw(value)))
            .collect(),
    };
    KeyValues {
        title: "Details",
        label_width: LABEL_WIDTH,
        entries,
    }
    .render(frame, area);
}

fn row_details(row: &Row) -> Vec<(&'static str, String)> {
    let or_none = |value: &Option<String>| {
        value
            .as_deref()
            .map_or_else(|| theme::NONE_TEXT.to_owned(), safe_text)
    };
    let mut details = match row {
        Row::Bucket(bucket) => vec![
            ("Bucket", safe_text(&bucket.name)),
            ("Region", or_none(&bucket.region)),
            ("Created", or_none(&bucket.created)),
        ],
        Row::Prefix(prefix) => vec![("Prefix", safe_text(prefix))],
        Row::Object(object) => vec![
            ("Key", safe_text(&object.key)),
            ("Size", format!("{} bytes", object.size)),
            ("Modified", or_none(&object.last_modified)),
            ("ETag", or_none(&object.etag)),
            ("Class", or_none(&object.storage_class)),
        ],
        Row::Match(found) => vec![
            ("Key", safe_text(&found.key)),
            ("Line", found.line.to_string()),
            ("Excerpt", safe_text(&found.excerpt)),
        ],
    };
    details.push(("", String::new()));
    details.push((
        "Next",
        match row {
            Row::Bucket(_) | Row::Prefix(_) => "Enter opens it".to_owned(),
            Row::Object(_) => "Enter previews it; d opens it as data".to_owned(),
            Row::Match(_) => "Enter previews the object".to_owned(),
        },
    ));
    details
}

fn location_body(form: &LocationForm, width: usize) -> Vec<Line<'static>> {
    vec![
        form.uri.line(width),
        Line::from(""),
        Line::from(Span::styled(
            "A bucket, or s3://bucket/prefix/. The role needs no permission to list the buckets.",
            theme::hint(),
        )),
    ]
}

fn search_body(form: &SearchForm, width: usize) -> Vec<Line<'static>> {
    let field = |label: &str, input: &crate::shell::tui::components::LineInput, on: bool| {
        let label = Span::styled(format!("{label:<13}"), theme::label());
        let available = width.saturating_sub(13);
        if on {
            let mut line = input.line(available);
            line.spans.insert(0, label);
            line
        } else {
            Line::from(vec![
                label,
                Span::raw(fit(&safe_text(input.as_str()), available)),
            ])
        }
    };
    let what = if form.content {
        "Reads each object under the prefix, to the bounds, and lists every line that contains the text."
    } else {
        "Lists every key under the prefix that contains the text; not a pattern, case-sensitive."
    };
    let mut body = vec![
        Line::from(vec![
            Span::styled(format!("{:<13}", "in"), theme::label()),
            Span::raw(safe_text(&location_uri(&form.location))),
        ]),
        field("text", &form.text, form.field == 0),
        field("max objects", &form.max_objects, form.field == 1),
        Line::from(""),
        Line::from(Span::styled(what, theme::hint())),
    ];
    if form.content {
        body.push(Line::from(Span::styled(
            "At most 8 MiB an object, 50 MiB and 1000 lines a search. Nothing is read before Enter.",
            theme::hint(),
        )));
    } else {
        body.push(Line::from(Span::styled(
            "Nothing is read before Enter.",
            theme::hint(),
        )));
    }
    body
}

fn modal(model: &S3Model, area: Rect) -> Option<Modal<'static>> {
    if model.modal.is_none()
        && let Some(form) = &model.form
    {
        let width = Modal::content_width(area);
        let (title, mut body) = match form {
            Form::Search(form) if form.content => ("Content search", search_body(form, width)),
            Form::Search(form) => ("Key search", search_body(form, width)),
            Form::Location(form) => ("Go to", location_body(form, width)),
        };
        if let Some(error) = form.error() {
            body.push(Line::from(""));
            body.push(Line::from(Span::styled(
                safe_text(error),
                Tone::Danger.style(),
            )));
        }
        return Some(Modal {
            title,
            tone: Tone::Info,
            body,
        });
    }
    let modal = match model.modal.as_ref()? {
        S3Modal::Help => help(&[
            ("↑↓ or j/k", "move; the next page loads at the end"),
            ("Enter", "open a bucket or prefix; preview an object"),
            ("← or Bksp", "up one level; back from a search"),
            ("/", "filter the rows already listed (no request)"),
            ("b", "go to a bucket or prefix by its name"),
            ("s", "key search: every key under the prefix"),
            ("g", "content search: read the objects' lines"),
            ("n", "the next range of the preview"),
            ("d", "the kurama data request for an object"),
            ("Esc", "stop what runs; the rows so far stay"),
            ("? or F1", "this help"),
        ]),
        S3Modal::Error(message) => Modal {
            title: "Error",
            tone: Tone::Danger,
            body: failure::body(message),
        },
        S3Modal::Handoff(action) => {
            let (signer, name) = match &action.args.source {
                S3Source::Section(name) => ("s3_source", name),
                S3Source::Profile(name) => ("aws_profile", name),
            };
            let row = |label: &str, value: String| {
                Line::from(vec![
                    Span::styled(format!("{label:<12}"), theme::label()),
                    Span::raw(value),
                ])
            };
            let provenance = &action.provenance;
            Modal {
                title: "Open as data",
                tone: Tone::Info,
                body: vec![
                    Line::from(Span::styled(
                        "kurama data describes its columns. Nothing runs until you do; data reads the object again.",
                        theme::hint(),
                    )),
                    Line::from(""),
                    row("from", safe_text(&action.args.from[0])),
                    row(signer, safe_text(name)),
                    row(
                        "etag",
                        provenance
                            .etag
                            .as_deref()
                            .map_or_else(|| theme::NONE_TEXT.to_owned(), safe_text),
                    ),
                    row("size", format!("{} bytes", provenance.size)),
                    Line::from(""),
                    Line::from(safe_text(&handoff_command(action))),
                    Line::from(""),
                    Line::from(Span::styled(
                        "y copies the command; Esc closes this.",
                        theme::hint(),
                    )),
                ],
            }
        }
    };
    Some(modal)
}

#[cfg(test)]
#[path = "view_snapshot_tests.rs"]
mod snapshot_tests;
