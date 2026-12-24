//! A number of a result over a date: the values at the ends of both axes as
//! the engine printed them, and the selected point marked, with its date and
//! its value above the plot. Dates that repeat are drawn as points, since a
//! line through them would join different things.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Chart, Dataset, GraphType, Paragraph};
use unicode_width::UnicodeWidthStr;

use super::fit;
use super::result_table::{cell_text, pad};
use crate::domain::functions::result_chart::{LineChart, Point};
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::database::DbResult;
use crate::shell::tui::theme;

/// The selected point, over the line.
const SELECTED_POINT: char = '◆';

pub struct LinePlot<'a> {
    pub chart: &'a LineChart,
    pub result: &'a DbResult,
    /// Index into the chart's points; `None` when the selected row has none.
    pub selected: Option<usize>,
    /// Whether the selected point is drawn as selected: only while the pane
    /// has the keys.
    pub focused: bool,
}

impl LinePlot<'_> {
    pub fn render(self, frame: &mut Frame, area: Rect) {
        let LineChart {
            time,
            number,
            points,
            lowest,
            highest,
            joined,
        } = self.chart;
        let column = |index: usize| safe_text(&self.result.columns[index].name);
        let cell = |row: usize, index: usize| cell_text(&self.result.rows[row][index]);
        let marker = theme::SELECTION_MARKER.width();
        let [title, reading, plot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(area);
        let title_text = format!("  {} over {}", column(*number), column(*time));
        frame.render_widget(
            Paragraph::new(Span::styled(title_text, theme::table_header())),
            title,
        );
        let selected = self.selected.map(|index| &points[index]);
        if let Some(point) = selected {
            let text = format!("{}  {}", cell(point.row, *time), cell(point.row, *number));
            let text = fit(&text, (reading.width as usize).saturating_sub(marker));
            let style = if self.focused {
                theme::selection()
            } else {
                theme::plain()
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(theme::SELECTION_MARKER, theme::selection()),
                    Span::styled(text, style),
                ])),
                reading,
            );
        }

        let (low, high) = (cell(*lowest, *number), cell(*highest, *number));
        let label = |text: &str| fit(text, plot.width as usize / 3);
        let numbers = if low == high {
            vec![String::new(), label(&low), String::new()]
        } else {
            vec![label(&low), label(&high)]
        };
        let numbers_width = numbers.iter().map(|text| text.width()).max().unwrap_or(0);
        let axis = |labels: Vec<String>| {
            Axis::default()
                .bounds([0.0, 1.0])
                .labels(labels)
                .style(theme::hint())
        };
        let places: Vec<(f64, f64)> = points.iter().map(|point| (point.x, point.y)).collect();
        let selected: Vec<(f64, f64)> = selected
            .map(|point| (point.x, point.y))
            .into_iter()
            .collect();
        let datasets = vec![
            Dataset::default()
                .data(&places)
                .marker(if *joined {
                    Marker::Braille
                } else {
                    Marker::Dot
                })
                .graph_type(if *joined {
                    GraphType::Line
                } else {
                    GraphType::Scatter
                })
                .style(theme::chart_mark()),
            Dataset::default()
                .data(&selected)
                .marker(Marker::Custom(SELECTED_POINT))
                .style(theme::cursor()),
        ];
        // The chart keeps a line for the dates; written here, each has half of
        // it, or all of it when there is one.
        let dates_axis = axis(vec![String::new(); 2]);
        let numbers_axis = axis(numbers).labels_alignment(Alignment::Right);
        frame.render_widget(
            Chart::new(datasets).x_axis(dates_axis).y_axis(numbers_axis),
            plot,
        );
        let [_, dates] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(plot);
        let [_, dates] = Layout::horizontal([
            Constraint::Length(numbers_width as u16 + 1),
            Constraint::Min(0),
        ])
        .areas(dates);
        let width = dates.width as usize;
        let date = |point: Option<&Point>| point.map(|point| cell(point.row, *time));
        let (first, last) = (
            date(points.first()).unwrap_or_default(),
            date(points.last()).unwrap_or_default(),
        );
        let line = if first == last {
            Line::from(fit(&first, width)).centered()
        } else {
            let last = fit(&last, width / 2);
            let room = width.saturating_sub(last.width());
            let first = fit(&first, room.saturating_sub(1));
            Line::from(format!("{}{last}", pad(&first, room)))
        };
        frame.render_widget(Paragraph::new(line.style(theme::hint())), dates);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::functions::result_chart::{Chart as ResultChart, ChartPlan, build_chart};
    use crate::domain::types::database::{DbColumn, DbEncoding};
    use crate::shell::tui::testing::{buffer_lines, render_frame};
    use serde_json::json;

    fn render(cells: &[[&str; 2]], width: u16) -> Vec<String> {
        let column = |name: &str| DbColumn {
            name: name.into(),
            data_type: None,
            encoding: DbEncoding::Text,
            storage: None,
        };
        let rows = cells.iter().map(|row| row.map(|cell| json!(cell)).to_vec());
        let result = DbResult::new(
            vec![column("日付"), column("total\u{7}")],
            rows.collect(),
            None,
            0,
        );
        let plan = ChartPlan::Line { time: 0, number: 1 };
        let Some(ResultChart::Line(chart)) = build_chart(&result, &plan) else {
            panic!("no line");
        };
        buffer_lines(&render_frame(width, 9, |frame| {
            LinePlot {
                chart: &chart,
                result: &result,
                selected: Some(cells.len() - 1),
                focused: true,
            }
            .render(frame, frame.area());
        }))
    }

    /// The ends of the axes are the cells, to the last digit, and the
    /// selected point is read out over the plot.
    #[test]
    fn the_axes_end_in_the_values_of_the_result() {
        let cells = [
            ["2024-03-01", "0.10"],
            ["2024-03-02", "12.50"],
            ["2024-03-03", "7"],
        ];
        let lines = render(&cells, 40);
        assert_eq!(lines[0], "  total\\u0007 over 日付");
        assert_eq!(lines[1], "▸ 2024-03-03  7");
        assert!(lines[2].starts_with("12.50│"), "{lines:#?}");
        assert!(lines[6].starts_with(" 0.10│"), "{lines:#?}");
        assert!(lines[4].ends_with('◆'), "{lines:#?}");
        assert_eq!(lines[8], "      2024-03-01              2024-03-03");
    }

    /// Three of them are one float, and only one is the largest.
    #[test]
    fn the_ends_of_long_decimals_are_chosen_by_their_digits() {
        let cells = [
            ["2024-03-01", "12345678901234567890.9"],
            ["2024-03-02", "5"],
            ["2024-03-03", "12345678901234567890.1"],
        ];
        let lines = render(&cells, 78);
        assert!(
            lines[2].starts_with("12345678901234567890.9│"),
            "{lines:#?}"
        );
        assert!(lines[6].contains(" 5│"), "{lines:#?}");
        let lines = render(&[cells[0], cells[2]], 78);
        assert!(
            lines[2].starts_with("12345678901234567890.9│"),
            "{lines:#?}"
        );
        assert!(
            lines[6].starts_with("12345678901234567890.1│"),
            "{lines:#?}"
        );
    }

    /// The one date of an axis has the room of both, and what still does not
    /// fit says that it goes on.
    #[test]
    fn one_date_is_named_in_full_and_a_cut_reading_says_so() {
        let cells = [["2024-03-01 10:00:00.123456+00", "0.12345678901234567890"]];
        let lines = render(&cells, 60);
        assert_eq!(lines[8].trim(), cells[0][0]);
        assert_eq!(
            lines[1],
            "▸ 2024-03-01 10:00:00.123456+00  0.12345678901234567890"
        );
        let lines = render(&cells, 40);
        assert_eq!(lines[1], "▸ 2024-03-01 10:00:00.123456+00  0.1234…");
    }

    /// Dates that repeat are points of their own, and a value every row
    /// shares is written once.
    #[test]
    fn points_are_not_joined_and_one_value_is_named_once() {
        let cells = [
            ["2024-03-01", "5"],
            ["2024-03-01", "5"],
            ["2024-03-02", "5"],
        ];
        let lines = render(&cells, 40);
        let plot = lines[2..].concat();
        assert_eq!(plot.matches('•').count(), 1, "{lines:#?}");
        assert_eq!(plot.matches('◆').count(), 1, "{lines:#?}");
        assert_eq!(plot.matches('5').count(), 1, "{lines:#?}");
    }
}
