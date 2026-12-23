//! A number of a result over a date: the values at the ends of both axes as
//! the engine printed them, and the selected point marked, with its date and
//! its value above the plot. Dates that repeat are drawn as points, since a
//! line through them would join different things.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Chart, Dataset, GraphType, Paragraph};

use super::fit;
use super::result_table::cell_text;
use crate::domain::functions::result_chart::{LineChart, Point};
use crate::domain::types::database::DbResult;
use crate::shell::cli::client::safe_text;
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
            joined,
        } = self.chart;
        let column = |index: usize| safe_text(&self.result.columns[index].name);
        let cell = |point: &Point, index: usize| cell_text(&self.result.rows[point.row][index]);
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
            let text = format!("{}  {}", cell(point, *time), cell(point, *number));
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

        // The two ends of an axis, or its one value in the middle.
        let label_width = plot.width as usize / 3;
        let ends = |low: Option<&Point>, high: Option<&Point>, is_flat: bool, index: usize| {
            let label = |point: Option<&Point>| {
                fit(
                    &point.map(|point| cell(point, index)).unwrap_or_default(),
                    label_width,
                )
            };
            if is_flat {
                vec![String::new(), label(low), String::new()]
            } else {
                vec![label(low), label(high)]
            }
        };
        let by_number = |a: &&Point, b: &&Point| a.y.total_cmp(&b.y);
        let (low, high) = (
            points.iter().min_by(by_number),
            points.iter().max_by(by_number),
        );
        let is_flat = |place: fn(&Point) -> f64| points.iter().all(|point| place(point) == 0.5);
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
        frame.render_widget(
            Chart::new(datasets)
                .x_axis(
                    axis(ends(points.first(), points.last(), is_flat(|p| p.x), *time))
                        .labels_alignment(Alignment::Right),
                )
                .y_axis(
                    axis(ends(low, high, is_flat(|p| p.y), *number))
                        .labels_alignment(Alignment::Right),
                ),
            plot,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::{DbColumn, DbEncoding};
    use crate::shell::tui::testing::{buffer_lines, render_frame};
    use serde_json::json;

    fn render(cells: &[[&str; 2]], places: &[(f64, f64)], joined: bool) -> Vec<String> {
        let column = |name: &str| DbColumn {
            name: name.into(),
            data_type: None,
            encoding: DbEncoding::Text,
        };
        let rows = cells.iter().map(|row| row.map(|cell| json!(cell)).to_vec());
        let result = DbResult::new(
            vec![column("日付"), column("total\u{7}")],
            rows.collect(),
            None,
            0,
        );
        let points = places.iter().enumerate();
        let chart = LineChart {
            time: 0,
            number: 1,
            points: points
                .map(|(row, (x, y))| Point { row, x: *x, y: *y })
                .collect(),
            joined,
        };
        buffer_lines(&render_frame(40, 9, |frame| {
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
        let lines = render(&cells, &[(0.0, 0.0), (0.5, 1.0), (1.0, 0.5)], true);
        assert_eq!(lines[0], "  total\\u{7} over 日付");
        assert_eq!(lines[1], "▸ 2024-03-03  7");
        assert!(lines[2].starts_with("12.50│"), "{lines:#?}");
        assert!(lines[6].starts_with(" 0.10│"), "{lines:#?}");
        assert!(lines[4].ends_with('◆'), "{lines:#?}");
        assert_eq!(
            lines[8].split_whitespace().collect::<Vec<_>>(),
            ["2024-03-01", "2024-03-03"]
        );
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
        let lines = render(&cells, &[(0.0, 0.5), (0.0, 0.5), (1.0, 0.5)], false);
        let plot = lines[2..].concat();
        assert_eq!(plot.matches('•').count(), 1, "{lines:#?}");
        assert_eq!(plot.matches('◆').count(), 1, "{lines:#?}");
        assert_eq!(plot.matches('5').count(), 1, "{lines:#?}");
    }
}
