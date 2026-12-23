//! What the mouse is on: what a click selects, and the pane the wheel moves.
//! The views fill the map while they draw, from the areas they draw into, so
//! the mouse is read off the same geometry as the frame under it.

use std::ops::Range;

use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

/// What a click selects, or the wheel moves. A click only ever selects: Enter
/// and the letters act.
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
    /// The wheel over a pane: it gets the keys, and then this arrow key.
    Wheel { pane: Pane, arrow: KeyCode },
}

/// What the arrow keys move once it has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The list on top: the screen's, or the open modal's.
    List,
    /// What is shown of its selected row, beside it.
    Detail,
}

/// Where a list was drawn: one row a line from the top of `area`, the first
/// one `rows.start`. `rows` may go on below the area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListRows {
    pub area: Rect,
    pub rows: Range<usize>,
}

#[derive(Debug, Default)]
pub struct ClickMap {
    targets: Vec<(Rect, ClickTarget)>,
    panes: Vec<(Rect, Pane)>,
}

impl ClickMap {
    pub fn add(&mut self, area: Rect, target: ClickTarget) {
        self.targets.push((area, target));
    }

    pub fn add_pane(&mut self, area: Rect, pane: Pane) {
        self.panes.push((area, pane));
    }

    /// A list drawn in `area`, and its rows.
    pub fn add_list(&mut self, area: Rect, list: ListRows) {
        self.add_pane(area, Pane::List);
        let first = list.rows.start;
        for (line, row) in list.area.rows().zip(list.rows) {
            self.add(line, ClickTarget::Row { row, first });
        }
    }

    pub fn at(&self, position: Position) -> Option<ClickTarget> {
        find_at(&self.targets, position)
    }

    /// What the mouse asks for: nothing beside every target, or over a pane
    /// that does not scroll.
    pub fn target_of(&self, mouse: MouseEvent) -> Option<ClickTarget> {
        let at = Position::new(mouse.column, mouse.row);
        let wheel = |arrow| {
            let pane = find_at(&self.panes, at)?;
            Some(ClickTarget::Wheel { pane, arrow })
        };
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.at(at),
            MouseEventKind::ScrollUp => wheel(KeyCode::Up),
            MouseEventKind::ScrollDown => wheel(KeyCode::Down),
            _ => None,
        }
    }
}

fn find_at<T: Copy>(areas: &[(Rect, T)], at: Position) -> Option<T> {
    let found = areas.iter().find(|(area, _)| area.contains(at));
    found.map(|(_, what)| *what)
}

#[cfg(test)]
#[path = "clicks_tests.rs"]
mod tests;
