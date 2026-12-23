//! What a result is shown as: its table, a chart, or a summary of its
//! columns. `v` goes from one to the next over the rows already fetched, so
//! nothing here can ask for more. The three share one selected cell: a bar or
//! a point is its row, a line of the summary its column. A chart is computed
//! when it opens and when its columns change, never while drawing.

use crossterm::event::KeyCode;

use super::model::Grid;
use crate::domain::functions::column_summary::{ColumnSummary, summarize_columns};
use crate::domain::functions::result_chart::{
    Chart, ChartPlan, build_chart, find_next_chart, plan_charts,
};
use crate::domain::types::database::DbResult;
use crate::shell::tui::components::list_navigation::moved_selection;

pub enum GridView {
    Table,
    Chart(ChartView),
    /// One per column.
    Summary(Vec<ColumnSummary>),
}

pub struct ChartView {
    /// The chart of each column when it is the selected one.
    plans: Vec<Option<ChartPlan>>,
    /// The chart of the selected column, or the first there is; `None` when
    /// nothing can be drawn.
    shown: Option<(ChartPlan, Chart)>,
}

impl ChartView {
    fn open(result: &DbResult, column: usize) -> Self {
        let mut view = Self {
            plans: plan_charts(result),
            shown: None,
        };
        view.draw_column(result, column);
        view
    }

    fn draw_column(&mut self, result: &DbResult, column: usize) {
        let plan = self.plans[column].as_ref();
        let plan = plan.or_else(|| self.plans.iter().flatten().next());
        self.shown = plan.and_then(|plan| Some((plan.clone(), build_chart(result, plan)?)));
    }

    pub fn chart(&self) -> Option<&Chart> {
        self.shown.as_ref().map(|(_, chart)| chart)
    }
}

impl Grid {
    pub(super) fn show_next_view(&mut self) {
        self.view = match self.view {
            GridView::Table => GridView::Chart(ChartView::open(&self.result, self.column)),
            GridView::Chart(_) => GridView::Summary(summarize_columns(&self.result)),
            GridView::Summary(_) => GridView::Table,
        };
    }

    /// Select a column, and draw its chart when one is shown.
    pub(super) fn select_column(&mut self, column: usize) {
        self.column = column;
        if let GridView::Chart(view) = &mut self.view {
            view.draw_column(&self.result, column);
        }
    }

    /// Whether the key was one of a chart or of a summary; the others are the
    /// table's, on the same cell.
    pub(super) fn move_in_view(&mut self, code: KeyCode) -> bool {
        match &self.view {
            GridView::Table => false,
            // Its lines are columns: no cell is on screen to open or copy.
            GridView::Summary(summaries) => {
                if code == KeyCode::Enter {
                    self.view = GridView::Chart(ChartView::open(&self.result, self.column));
                } else if let Some(column) = moved_selection(code, self.column, summaries.len()) {
                    self.column = column;
                }
                true
            }
            GridView::Chart(view) => {
                let plan = view.shown.as_ref().map(|(plan, _)| plan);
                let next = |forward| find_next_chart(&view.plans, self.column, plan, forward);
                let column = match code {
                    KeyCode::Left | KeyCode::Char('h') => next(false),
                    KeyCode::Right | KeyCode::Char('l') => next(true),
                    _ => {
                        let Some((_, chart)) = &view.shown else {
                            return true;
                        };
                        let rows = chart.marked_rows();
                        let mark = chart.find_mark(&self.result, self.row);
                        let moved = moved_selection(code, mark.unwrap_or(0), rows.len());
                        // From a row without a mark every way leads to the
                        // first one, but the way to the last.
                        let moved = match (mark, code) {
                            (None, KeyCode::End) | (Some(_), _) => moved,
                            (None, _) => moved.map(|_| 0),
                        };
                        if let Some(moved) = moved {
                            self.row = rows[moved];
                        }
                        // The other keys act on a cell, which is on screen
                        // only as the selected mark.
                        return moved.is_some() || mark.is_none();
                    }
                };
                if let Some(column) = column {
                    self.select_column(column);
                }
                true
            }
        }
    }
}

#[cfg(test)]
#[path = "grid_view_tests.rs"]
mod tests;
