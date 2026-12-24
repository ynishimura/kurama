//! The bars of a result, one line each: the name, the value as the engine
//! printed it, and a bar from zero. A value below zero goes to the left of
//! the axis, an infinite one ends in an arrow, and a cell that is no amount
//! has its text and no bar.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::symbols::block;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::fit;
use super::result_table::{cell_text, pad};
use crate::domain::functions::cell_key::share_of_span;
use crate::domain::functions::result_chart::{Bar, BarChart};
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::database::DbResult;
use crate::shell::tui::theme;

/// Between the names a bar is made of.
const JOINT: &str = " / ";
/// Space between two columns.
const GAP: usize = 2;
/// The right half of a cell: no glyph fills less of it from the right.
const RIGHT_HALF: &str = "▐";
const AXIS: &str = "│";

pub struct BarList<'a> {
    pub chart: &'a BarChart,
    pub result: &'a DbResult,
    /// Index into the chart's bars.
    pub selected: usize,
    /// Whether the selected bar is drawn as selected: only while the pane
    /// has the keys.
    pub focused: bool,
}

impl BarList<'_> {
    pub fn render(self, frame: &mut Frame, area: Rect) {
        let marker = theme::SELECTION_MARKER.width();
        let available = (area.width as usize).saturating_sub(marker);
        let column = |index: usize| safe_text(&self.result.columns[index].name);
        let names: Vec<String> = self
            .chart
            .names
            .iter()
            .map(|index| column(*index))
            .collect();
        let header = (
            names.join(JOINT),
            self.chart.number.map_or_else(|| "rows".to_owned(), column),
        );
        let rows: Vec<(String, String)> = self
            .chart
            .bars
            .iter()
            .map(|bar| (self.name(bar), self.value(bar)))
            .collect();
        // The names and the values take a third of the width each, at most.
        let widest = |side: fn(&(String, String)) -> &str| {
            let widths = rows.iter().chain([&header]).map(|row| side(row).width());
            widths.max().unwrap_or(0).min(available / 3)
        };
        let (name_width, value_width) = (widest(|row| &row.0), widest(|row| &row.1));
        let bar_width = available.saturating_sub(name_width + value_width + 2 * GAP);
        let columns = |(name, value): &(String, String)| {
            let value = fit(value, value_width);
            let blank = " ".repeat(value_width - value.width());
            format!(
                "{}{blank}{value}",
                pad(&fit(name, name_width), name_width + GAP)
            )
        };

        let height = (area.height as usize).saturating_sub(1);
        let first = (self.selected + 1).saturating_sub(height.max(1));
        let mut lines = vec![Line::from(vec![
            Span::raw(" ".repeat(marker)),
            Span::styled(columns(&header), theme::table_header()),
        ])];
        for (index, row) in rows.iter().enumerate().skip(first).take(height) {
            let selected = index == self.selected;
            let style = if selected && self.focused {
                theme::selection()
            } else {
                theme::plain()
            };
            let mark = if selected {
                Span::styled(theme::SELECTION_MARKER, theme::selection())
            } else {
                Span::raw(" ".repeat(marker))
            };
            let bar = &self.chart.bars[index];
            lines.push(Line::from(vec![
                mark,
                Span::styled(columns(row), style),
                Span::raw(" ".repeat(GAP)),
                Span::styled(
                    draw_bar(bar.amount, self.chart.low, self.chart.high, bar_width),
                    theme::chart_mark(),
                ),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn name(&self, bar: &Bar) -> String {
        let row = &self.result.rows[bar.row];
        let names = self.chart.names.iter().map(|index| cell_text(&row[*index]));
        names.collect::<Vec<_>>().join(JOINT)
    }

    fn value(&self, bar: &Bar) -> String {
        match (self.chart.number, bar.amount) {
            (Some(number), _) => cell_text(&self.result.rows[bar.row][number]),
            (None, count) => count.unwrap_or_default().to_string(),
        }
    }
}

/// One bar in `width` columns, on an axis from `low` to `high`. A value that
/// is not zero is never drawn as nothing.
fn draw_bar(amount: Option<f64>, low: f64, high: f64, width: usize) -> String {
    let axis = if low < 0.0 && high > 0.0 { AXIS } else { "" };
    let room = width.saturating_sub(axis.width());
    let left = (share_of_span(0.0, low, high) * room as f64).round() as usize;
    let left = if axis.is_empty() {
        left
    } else {
        // Both sides have something to show.
        left.min(room.saturating_sub(1)).max(1)
    };
    let right = room.saturating_sub(left);
    // One scale for both sides, so equal sizes have equal lengths.
    let per_column = (high / right as f64).max(-low / left as f64);
    let blank = |columns: usize| " ".repeat(columns);
    let full = |columns: usize| block::FULL.repeat(columns);
    let columns = amount.unwrap_or(0.0).abs() / per_column;
    let (before, after) = match amount {
        Some(f64::NEG_INFINITY) if left > 0 => (format!("←{}", full(left - 1)), String::new()),
        Some(f64::INFINITY) if right > 0 => (blank(left), format!("{}→", full(right - 1))),
        Some(amount) if amount < 0.0 => {
            let halves = ((columns * 2.0).round() as usize).max(1).min(left * 2);
            let bar = format!("{}{}", RIGHT_HALF.repeat(halves % 2), full(halves / 2));
            (format!("{}{bar}", blank(left - bar.width())), String::new())
        }
        Some(amount) if amount > 0.0 => {
            let eighths = ((columns * 8.0).round() as usize).max(1).min(right * 8);
            let rest = [
                "",
                block::ONE_EIGHTH,
                block::ONE_QUARTER,
                block::THREE_EIGHTHS,
                block::HALF,
                block::FIVE_EIGHTHS,
                block::THREE_QUARTERS,
                block::SEVEN_EIGHTHS,
            ][eighths % 8];
            (blank(left), format!("{}{rest}", full(eighths / 8)))
        }
        _ => (blank(left), String::new()),
    };
    format!("{before}{axis}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::{DbColumn, DbEncoding};
    use crate::shell::tui::testing::{buffer_lines, render_frame};
    use serde_json::json;

    /// Bars on a 40 column screen, the last one selected.
    fn render(rows: &[[&str; 2]], names: &[usize], height: u16) -> Vec<String> {
        let column = |name: &str| DbColumn {
            name: name.into(),
            data_type: None,
            encoding: DbEncoding::Text,
            storage: None,
        };
        let cells = rows.iter().map(|row| row.map(|cell| json!(cell)).to_vec());
        let result = DbResult::new(
            vec![column("地域"), column("total\u{7}")],
            cells.collect(),
            None,
            0,
        );
        let bars = rows.iter().enumerate().map(|(row, [_, total])| Bar {
            row,
            amount: total.parse().ok(),
        });
        let chart = BarChart {
            names: names.to_vec(),
            number: Some(1),
            bars: bars.collect(),
            low: 0.0,
            high: 200.0,
        };
        buffer_lines(&render_frame(40, height, |frame| {
            BarList {
                chart: &chart,
                result: &result,
                selected: rows.len() - 1,
                focused: true,
            }
            .render(frame, frame.area());
        }))
    }

    /// A full-width name takes two columns a character, and the bars still
    /// begin in one line; a control character is written out.
    #[test]
    fn names_values_and_bars_line_up() {
        let rows = [["東京", "200"], ["a\u{1b}[2J", "100"], ["福岡", "n/a"]];
        assert_eq!(
            render(&rows, &[0], 4),
            [
                "  地域        total\\u0007",
                "  東京                200  █████████████",
                "  a\\u001b[2J          100  ██████▌",
                "▸ 福岡                n/a",
            ]
        );
    }

    /// The selected bar stays in view, and two columns make one name.
    #[test]
    fn a_long_list_scrolls_to_the_selected_bar() {
        let rows = [["a", "1"], ["b", "2"], ["c", "3"], ["d", "4"]];
        let lines = render(&rows, &[0, 1], 3);
        assert!(lines[0].starts_with("  地域 / tota…"), "{lines:#?}");
        assert!(lines[1].starts_with("  c / 3"), "{lines:#?}");
        assert!(lines[2].starts_with("▸ d / 4"), "{lines:#?}");
    }

    #[test]
    fn a_bar_is_as_long_as_its_share_and_never_nothing() {
        let bar = |amount| draw_bar(Some(amount), 0.0, 100.0, 10);
        assert_eq!(bar(100.0), "██████████");
        assert_eq!(bar(55.0), "█████▌");
        assert_eq!(bar(0.001), "▏");
        assert_eq!(bar(0.0), "");
        assert_eq!(bar(f64::INFINITY), "█████████→");
        assert_eq!(draw_bar(None, 0.0, 100.0, 10), "");
    }

    #[test]
    fn a_value_below_zero_goes_left_of_the_axis() {
        let bar = |amount| draw_bar(Some(amount), -50.0, 100.0, 16);
        assert_eq!(bar(100.0), "     │██████████");
        assert_eq!(bar(-50.0), "█████│");
        assert_eq!(bar(-25.0), "  ▐██│");
        assert_eq!(bar(-0.001), "    ▐│");
        assert_eq!(bar(0.0), "     │");
        assert_eq!(bar(f64::NEG_INFINITY), "←████│");
        // Nothing above zero: the whole width is below it.
        assert_eq!(draw_bar(Some(-5.0), -10.0, 0.0, 4), "  ██");
    }

    /// A side too small for a column of its own still has one, whatever is on
    /// the other side and however narrow the screen is.
    #[test]
    fn a_small_side_of_the_axis_is_never_lost() {
        assert_eq!(draw_bar(Some(-3.5), -3.5, 9e18, 9), "▐│");
        assert_eq!(draw_bar(Some(3.5), -9e18, 3.5, 9), "       │▏");
        for width in 0..12 {
            for (low, high) in [(0.0, 5.0), (-5.0, 0.0), (-5.0, 1e9), (-1e9, 5.0)] {
                for amount in [f64::NEG_INFINITY, low, -0.1, 0.0, 0.1, high, f64::INFINITY] {
                    let bar = draw_bar(Some(amount), low, high, width);
                    assert!(bar.width() <= width.max(2), "{width}: {bar:?}");
                }
            }
        }
    }

    /// The far ends of a float neither overflow nor vanish.
    #[test]
    fn the_largest_numbers_fill_their_side() {
        let bar = |amount| draw_bar(Some(amount), f64::MIN, f64::MAX, 9);
        assert_eq!(bar(f64::MAX), "    │████");
        assert_eq!(bar(f64::MIN), "████│");
    }
}
