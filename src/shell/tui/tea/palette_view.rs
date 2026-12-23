//! The command palette's modal: the query, the matches (kind, name, what tells
//! it from others and the key that does it too) with the selected one marked,
//! and how many there are.

use std::ops::Range;

use ratatui::Frame;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::palette::{MAX_MATCHES, Palette, PaletteItem, PaletteScope};
use super::palette_items::PaletteTarget;
use crate::shell::tui::clicks::ListRows;
use crate::shell::tui::components::{Modal, fit, fit_middle};
use crate::shell::tui::layout::{below, first_shown, palette_rows};
use crate::shell::tui::theme::{self, Tone};

const MAX_WIDTH: u16 = 100;
/// Width of the kind column (`history`), and the space after it.
const KIND_WIDTH: usize = 9;
/// Width of the key column (`r Enter`), and the space before it.
const KEY_WIDTH: usize = 9;
/// The matches start below the query and a blank line.
const FIRST_MATCH: u16 = 2;

pub const fn title(scope: PaletteScope) -> &'static str {
    match scope {
        PaletteScope::Everything => "Go to or run",
        PaletteScope::Providers => "Add a provider",
    }
}

/// Shown until something is typed.
const fn examples(scope: PaletteScope) -> &'static str {
    match scope {
        PaletteScope::Everything => " a name or an action: console dev, login github",
        PaletteScope::Providers => " a provider's name: github, google-sheets",
    }
}

/// Draw the palette over the screen; says where its matches are.
pub fn render(frame: &mut Frame, palette: &Palette) -> ListRows {
    let area = frame.area();
    let width = Modal::content_width_within(area, MAX_WIDTH);
    let (body, matches) = body(palette, width, palette_rows(area.height));
    let modal = Modal {
        title: title(palette.scope),
        tone: Tone::Info,
        body,
    };
    let text = modal.render_list(frame, area, MAX_WIDTH);
    ListRows {
        area: below(text, FIRST_MATCH),
        rows: matches,
    }
}

/// The lines of the box, and which matches they show.
fn body(palette: &Palette, width: usize, rows: usize) -> (Vec<Line<'static>>, Range<usize>) {
    let label = "> ";
    let mut query = palette.input.line(width.saturating_sub(label.width()));
    query.spans.insert(0, Span::styled(label, theme::key()));
    if palette.input.is_empty() {
        let room = width.saturating_sub(query.width());
        query.push_span(Span::styled(
            fit(examples(palette.scope), room),
            theme::hint(),
        ));
    }
    let mut body = vec![query, Line::default()];
    if palette.matches.is_empty() {
        body.push(Line::from(Span::styled("Nothing matches.", theme::hint())));
    }
    let start = first_shown(palette.first, palette.selected, palette.matches.len(), rows);
    let matches = start..palette.matches.len().min(start + rows);
    let shown: Vec<&PaletteItem> = palette.matches[matches.clone()]
        .iter()
        .map(|index| &palette.items[*index])
        .collect();
    // The names share a column that leaves the details at least a third.
    let columns = width.saturating_sub(theme::SELECTION_MARKER.width() + KIND_WIDTH + KEY_WIDTH);
    let widest = shown.iter().map(|item| item.name.width()).max();
    let name_width = widest.unwrap_or_default().min(columns * 2 / 3);
    let detail_width = columns.saturating_sub(name_width + 2);
    for (position, item) in (start..).zip(&shown) {
        let cells = [
            (pad(item.kind, KIND_WIDTH), theme::label()),
            (
                pad(&fit_middle(&item.name, name_width), name_width),
                theme::plain(),
            ),
            (
                format!("  {}", pad(&item.detail, detail_width)),
                theme::hint(),
            ),
            (format!("{:>KEY_WIDTH$}", item.key), theme::key()),
        ];
        let selected = position == palette.selected;
        let marker = if selected {
            Span::styled(theme::SELECTION_MARKER, theme::selection())
        } else {
            Span::raw("  ")
        };
        let cells = cells.map(|(text, style)| {
            Span::styled(text, if selected { theme::selection() } else { style })
        });
        body.push(Line::from_iter([marker].into_iter().chain(cells)));
    }
    body.push(Line::default());
    // Names that differ only where they are cut are told apart here.
    let cut = palette
        .selected_item()
        .filter(|item| item.name.width() > name_width);
    body.push(Line::from(match cut {
        Some(item) => Span::styled(fit_middle(&item.name, width), theme::plain()),
        None => Span::styled(fit(&caption(palette), width), theme::hint()),
    }));
    (body, matches)
}

fn caption(palette: &Palette) -> String {
    let more = if palette.matches.len() == MAX_MATCHES {
        "+"
    } else {
        ""
    };
    let enter = match palette.selected_item().map(|item| &item.target) {
        Some(PaletteTarget::Show(_)) => " · Enter goes there",
        Some(PaletteTarget::Add(_)) => " · Enter sets it up",
        Some(_) => " · Enter runs it",
        None => "",
    };
    let order = if palette.input.is_empty() && !palette.recent.is_empty() {
        " · the last used first"
    } else {
        ""
    };
    format!(
        "{}{more} of {}{enter}{order}",
        palette.matches.len(),
        palette.items.len()
    )
}

/// `text` cut or filled to `width` columns.
fn pad(text: &str, width: usize) -> String {
    let text = fit(text, width);
    let fill = " ".repeat(width.saturating_sub(text.width()));
    text + &fill
}
