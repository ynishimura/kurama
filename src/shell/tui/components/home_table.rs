//! The home screen's list as a table, with its loading and empty states: the
//! kind, the name and the state of each row.

use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState, Wrap};
use unicode_width::UnicodeWidthStr;

use super::{fit, panel};
use crate::shell::tui::clicks::ListRows;
use crate::shell::tui::layout::{below, first_shown};
use crate::shell::tui::tea::rows::HomeRow;
use crate::shell::tui::theme;

const KIND_WIDTH: u16 = 4;
/// `valid (11h 59m)` is the longest state of a credential; it always fits.
const STATE_MIN_WIDTH: u16 = 15;
/// Below this width the name column shows an ellipsis instead of squeezing
/// the state column.
const NAME_MIN_WIDTH: u16 = 8;

const COLUMNS: [&str; 4] = ["", "KIND", "NAME", "STATE"];

pub struct HomeTable<'a> {
    pub title: &'a str,
    pub rows: Vec<&'a HomeRow>,
    pub selected: usize,
    /// See `first_shown`.
    pub first: usize,
    pub loading: bool,
    /// Shown instead of the table when `rows` is empty and not loading. An
    /// indented line is something to type, and stands out as a key does.
    pub empty_message: &'a str,
}

impl HomeTable<'_> {
    /// Draw the table; says where its rows are.
    pub fn render(self, frame: &mut Frame, area: Rect) -> ListRows {
        let block = panel(self.title);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if self.loading {
            frame.render_widget(
                Paragraph::new(Span::styled("Loading…", theme::hint())),
                inner,
            );
            return ListRows::default();
        }
        if self.rows.is_empty() {
            let lines: Vec<Line> = self
                .empty_message
                .lines()
                .map(|line| {
                    let style = if line.starts_with("  ") {
                        theme::key()
                    } else {
                        theme::hint()
                    };
                    Line::styled(line, style)
                })
                .collect();
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
            return ListRows::default();
        }

        let marker_width = theme::SELECTION_MARKER.width() as u16;
        let column_gaps = 3;
        let fixed = marker_width + 1 + KIND_WIDTH + STATE_MIN_WIDTH + column_gaps;
        let longest_name = self
            .rows
            .iter()
            .map(|row| row.id.name.width() as u16)
            .chain(std::iter::once(COLUMNS[2].width() as u16))
            .max()
            .unwrap_or(0);
        let name_width = longest_name
            .min(inner.width.saturating_sub(fixed))
            .max(NAME_MIN_WIDTH.min(longest_name));
        let state_width = inner
            .width
            .saturating_sub(fixed - STATE_MIN_WIDTH + name_width);

        let rows = self.rows.iter().map(|row| {
            let marker = match row {
                row if row.active => theme::ACTIVE_MARKER,
                row if row.connects() => theme::CONNECT_MARKER,
                _ => "",
            };
            Row::new([
                Cell::from(marker),
                Cell::from(row.id.kind.column()),
                Cell::from(fit(&row.id.name, name_width as usize)),
                Cell::from(Span::styled(
                    fit(&row.state, state_width as usize),
                    theme::session_style(&row.state),
                )),
            ])
        });
        let table = Table::new(
            rows,
            [
                Constraint::Length(1),
                Constraint::Length(KIND_WIDTH),
                Constraint::Length(name_width),
                Constraint::Min(STATE_MIN_WIDTH),
            ],
        )
        .header(Row::new(COLUMNS).style(theme::table_header()))
        .row_highlight_style(theme::selection())
        .highlight_symbol(theme::SELECTION_MARKER);
        let count = self.rows.len();
        let rows = below(inner, 1);
        let first = first_shown(self.first, self.selected, count, rows.height as usize);
        let mut state = TableState::default()
            .with_offset(first)
            .with_selected(self.selected);
        frame.render_stateful_widget(table, inner, &mut state);
        ListRows {
            area: rows,
            rows: first..count,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::fixtures::profile_row;
    use crate::shell::tui::testing::render_lines;

    fn render(names: &[&str], selected: usize, height: u16) -> Vec<String> {
        let rows: Vec<HomeRow> = names.iter().map(|name| profile_row(name)).collect();
        let table = HomeTable {
            title: "AWS profiles",
            rows: rows.iter().collect(),
            selected,
            first: 0,
            loading: false,
            empty_message: "",
        };
        render_lines(40, height, |frame| {
            table.render(frame, frame.area());
        })
    }

    #[test]
    fn long_names_are_cut_with_an_ellipsis_and_the_state_stays_visible() {
        let lines = render(&["a-very-long-profile-name-that-does-not-fit"], 0, 4);
        assert_eq!(lines[1], "┃     KIND NAME        STATE           ┃");
        assert_eq!(lines[2], "┃ ▸   aws  a-very-lon… -               ┃");
    }

    #[test]
    fn the_selected_row_scrolls_into_view() {
        let names: Vec<String> = (0..20).map(|i| format!("profile-{i:02}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let lines = render(&names, 19, 6);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("▸   aws  profile-19")),
            "{lines:#?}"
        );
    }
}
