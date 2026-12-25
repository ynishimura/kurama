//! Pure rendering of a result as a table, a chart or a summary. A chart and a
//! summary of a cut result say so above them, whatever the status line has to
//! say meanwhile.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::grid_view::GridView;
use super::model::Grid;
use crate::domain::functions::result_chart::Chart;
use crate::shell::tui::clicks::ClickMap;
use crate::shell::tui::components::{BarList, LinePlot, ResultTable, SummaryTable};
use crate::shell::tui::theme::{self, Tone};

/// Draw the result; says whether a visible cell of the table was cut to fit.
/// Only the table's cells can be clicked.
pub fn render_grid(
    frame: &mut Frame,
    area: Rect,
    grid: &Grid,
    focused: bool,
    clicks: &mut ClickMap,
) -> bool {
    let result = &grid.result;
    let chart = match &grid.view {
        GridView::Table => {
            let names = result.columns.iter().map(|column| column.name.as_str());
            return ResultTable {
                columns: names.collect(),
                rows: &result.rows,
                selected_row: grid.row,
                selected_column: grid.column,
                first: grid.first,
                focused,
            }
            .render(frame, area, clicks);
        }
        GridView::Summary(summaries) => {
            let area = render_notes(frame, area, partial_note(grid));
            SummaryTable {
                columns: &result.columns,
                summaries,
                selected: grid.column,
                focused,
            }
            .render(frame, area);
            return false;
        }
        GridView::Chart(view) => view.chart(),
    };
    let partial = partial_note(grid);
    match chart {
        Some(Chart::Bars(chart_bars)) => {
            let area = render_notes(frame, area, partial);
            BarList {
                chart: chart_bars,
                result,
                selected: chart
                    .and_then(|chart| chart.find_mark(result, grid.row))
                    .unwrap_or(0),
                focused,
            }
            .render(frame, area);
        }
        Some(Chart::Line(line)) => {
            let left_out = match result.row_count - line.points.len() {
                0 => None,
                1 => Some("1 row".to_owned()),
                rows => Some(format!("{rows} rows")),
            }
            .map(|rows| format!("{rows} left out: the date or number has no place on the axes."))
            .map(|text| Line::from(Span::styled(text, theme::hint())));
            let area = render_notes(frame, area, partial.into_iter().chain(left_out));
            LinePlot {
                chart: line,
                result,
                selected: chart.and_then(|chart| chart.find_mark(result, grid.row)),
                focused,
            }
            .render(frame, area);
        }
        None => {
            let nothing = "Nothing to chart in these columns. v shows a summary of each.";
            frame.render_widget(
                Paragraph::new(Span::styled(nothing, theme::hint())).wrap(Wrap { trim: true }),
                area,
            );
        }
    }
    false
}

fn partial_note(grid: &Grid) -> Option<Line<'static>> {
    let rows = match grid.result.row_count {
        1 => "row was".to_owned(),
        rows => format!("{rows} rows were"),
    };
    let text = format!("Partial: only the first {rows} read; more rows exist.");
    grid.result
        .truncated()
        .then(|| Line::from(Span::styled(text, Tone::Warning.style())))
}

/// One line each at the top; the rest of the area is what they are about.
fn render_notes(
    frame: &mut Frame,
    area: Rect,
    notes: impl IntoIterator<Item = Line<'static>>,
) -> Rect {
    let notes: Vec<Line> = notes.into_iter().collect();
    let [top, rest] =
        Layout::vertical([Constraint::Length(notes.len() as u16), Constraint::Min(0)]).areas(area);
    frame.render_widget(Paragraph::new(notes), top);
    rest
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::domain::types::database::{DbResult, DbStopReason};
    use crate::shell::tui::database::model::DbModel;
    use crate::shell::tui::database::testing::fixtures;
    use crate::shell::tui::database::view::render;
    use crate::shell::tui::testing::{buffer_lines, render_frame};

    fn screen(model: &DbModel) -> String {
        buffer_lines(&render_frame(80, 24, |frame| render(frame, model))).join("\n")
    }

    /// The preview of the fixtures was cut; what the status line says about
    /// it gives way to a running request, the note over a view does not.
    #[test]
    fn db_tui_a_cut_result_stays_labelled_while_the_next_request_runs() {
        let note = "Partial: only the first 3 rows were read; more rows exist.";
        let mut model = fixtures::preview();
        assert!(!screen(&model).contains(note));
        for view in ["chart", "summary"] {
            model.preview.as_mut().unwrap().show_next_view();
            model.running = None;
            assert!(screen(&model).contains(note), "{view}");
            model.running = fixtures::running().running;
            let running = screen(&model);
            assert!(
                running.contains(note) && running.contains("Esc stops it"),
                "{running}"
            );
        }
    }

    /// A line has a note of its own, which comes under the first one.
    #[test]
    fn db_tui_a_line_of_a_cut_result_says_what_it_leaves_out_too() {
        let mut model = fixtures::result();
        let row = |day: &str, orders| vec![json!(day), orders];
        let rows = vec![
            row("2024-03-01", json!("4")),
            row("2024-03-02", Value::Null),
        ];
        let grid = model.result.as_mut().unwrap();
        let columns = vec![
            fixtures::text("day", "date"),
            fixtures::text("orders", "bigint"),
        ];
        grid.result = DbResult::new(
            columns,
            fixtures::cells(rows),
            Some(DbStopReason::MaxRows),
            0,
        );
        grid.show_next_view();
        let screen = screen(&model);
        let notes: Vec<_> = ["Partial: only the first 2 rows", "1 row left out: "]
            .iter()
            .map(|note| screen.lines().position(|line| line.contains(note)))
            .collect();
        assert_eq!(notes, [Some(2), Some(3)], "{screen}");
    }

    /// NULL has no number, and an infinite one has no place: one sentence is
    /// true of both.
    #[test]
    fn db_tui_a_row_left_out_is_not_said_to_have_no_number() {
        let mut model = fixtures::result();
        let row = |day: &str, orders| vec![json!(day), orders];
        let grid = model.result.as_mut().unwrap();
        grid.result.columns = vec![
            fixtures::text("day", "date"),
            fixtures::text("orders", "numeric"),
        ];
        let rows = vec![
            row("2024-03-01", json!("4")),
            row("2024-03-02", json!("Infinity")),
            row("2024-03-03", Value::Null),
        ];
        let columns = std::mem::take(&mut grid.result.columns);
        grid.result = DbResult::new(columns, fixtures::cells(rows), None, 0);
        grid.show_next_view();
        let screen = screen(&model);
        let note = "2 rows left out: the date or number has no place on the axes.";
        assert!(screen.contains(note), "{screen}");
    }

    /// Every row there is: nothing to warn about.
    #[test]
    fn db_tui_a_whole_result_is_not_called_partial() {
        let mut model = fixtures::result();
        for _ in 0..2 {
            model.result.as_mut().unwrap().show_next_view();
            assert!(!screen(&model).contains("Partial"));
        }
    }
}
