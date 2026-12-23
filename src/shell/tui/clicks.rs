//! What a click on the frame selects. The views fill the map while they
//! draw, from the areas they draw into, so a click is read off the same
//! geometry as the frame it lands on.

use std::ops::Range;

use ratatui::layout::{Position, Rect};

/// What a click selects. It only ever selects: Enter and the letters act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickTarget {
    /// A tab, by its position.
    Tab(usize),
    /// A row of the list on top: the screen's, or the open modal's.
    /// `first` is the row at its top, which stays there.
    Row { row: usize, first: usize },
    /// A cell of a result, and the row and column it is shown from.
    Cell {
        row: usize,
        column: usize,
        first: (usize, usize),
    },
}

/// Where a list was drawn: one row a line from the top of `area`, the first
/// one `rows.start`. `rows` may go on below the area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListRows {
    pub area: Rect,
    pub rows: Range<usize>,
}

#[derive(Debug, Default)]
pub struct ClickMap(Vec<(Rect, ClickTarget)>);

impl ClickMap {
    pub fn add(&mut self, area: Rect, target: ClickTarget) {
        self.0.push((area, target));
    }

    pub fn add_rows(&mut self, list: ListRows) {
        let first = list.rows.start;
        for (line, row) in list.area.rows().zip(list.rows) {
            self.add(line, ClickTarget::Row { row, first });
        }
    }

    pub fn at(&self, position: Position) -> Option<ClickTarget> {
        self.0
            .iter()
            .find(|(area, _)| area.contains(position))
            .map(|(_, target)| *target)
    }
}

#[cfg(test)]
#[path = "clicks_tests.rs"]
mod tests;
