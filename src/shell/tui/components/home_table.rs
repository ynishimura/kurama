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
        let fixed = marker_width + 1 + KIND_WIDTH + column_gaps;
        let available = inner.width.saturating_sub(fixed);
        let longest = |column: usize, text: fn(&HomeRow) -> &str| {
            let texts = self.rows.iter().map(|row| text(row));
            let widths = texts.chain([COLUMNS[column]]).map(UnicodeWidthStr::width);
            widths.max().unwrap_or_default() as u16
        };
        let (name, state) = (longest(2, |row| &row.id.name), longest(3, |row| &row.state));
        // Where both do not fit, no text of one leaves the other less than
        // half.
        let name_width = name.min(available.saturating_sub(state).max(available / 2));
        let state_width = available - name_width;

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
                Constraint::Length(state_width),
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

    fn render(rows: &[HomeRow], selected: usize, height: u16) -> Vec<String> {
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

    /// Each column gets what it needs; where both need more than there is, no
    /// single long text leaves the other column less than half.
    #[test]
    fn a_long_name_and_a_long_state_share_the_width() {
        let lines = |name, state: &str| {
            let row = HomeRow {
                state: state.to_owned(),
                ..profile_row(name)
            };
            render(&[row], 0, 4)[1..3].to_vec()
        };
        let (long, text) = ("a-very-long-profile-name", "a description that is long");
        assert_eq!(
            lines(long, "ready"),
            [
                "┃     KIND NAME                  STATE ┃",
                "┃ ▸   aws  a-very-long-profile-… ready ┃",
            ]
        );
        assert_eq!(
            lines("dev", text),
            [
                "┃     KIND NAME STATE                  ┃",
                "┃ ▸   aws  dev  a description that is… ┃",
            ]
        );
        assert_eq!(
            lines(long, text),
            [
                "┃     KIND NAME          STATE         ┃",
                "┃ ▸   aws  a-very-long-… a descriptio… ┃",
            ]
        );
    }

    #[test]
    fn the_selected_row_scrolls_into_view() {
        let row = |index| profile_row(&format!("profile-{index:02}"));
        let rows: Vec<HomeRow> = (0..20).map(row).collect();
        let lines = render(&rows, 19, 6);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("▸   aws  profile-19")),
            "{lines:#?}"
        );
    }
}
