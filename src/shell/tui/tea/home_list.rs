//! The one list of the home screen: every row there is, the tab and the
//! search that narrow it, and the selected row. What is shown is worked out
//! from these each time. The selected row is remembered by what it is, not by
//! its place, and only a person changes it, by moving, searching or using a
//! row, or the row being gone: a tab or a search that hides it highlights its
//! own first row meanwhile. Pure.

use crossterm::event::KeyCode;
use strum::VariantArray;

use super::rows::{AwsProfile, HomeRow, Kind, RowId};
use crate::shell::tui::components::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

/// What the list shows of its rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Only(Kind),
}

impl Tab {
    /// Every tab, in the order of the digits: `0` is `All`.
    pub fn every() -> impl Iterator<Item = Tab> {
        let kinds = Kind::VARIANTS.iter().copied();
        std::iter::once(Tab::All).chain(kinds.map(Tab::Only))
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::All => "All",
            Tab::Only(kind) => kind.label(),
        }
    }

    /// The tab a key leads to: a digit, `Tab` for the next and `Shift-Tab` for
    /// the previous.
    pub fn for_key(self, key: KeyCode) -> Option<Tab> {
        let count = Tab::every().count();
        let index = Tab::every().position(|tab| tab == self)?;
        Tab::every().nth(match key {
            KeyCode::Char(digit) => digit.to_digit(10)? as usize,
            KeyCode::Tab => (index + 1) % count,
            KeyCode::BackTab => (index + count - 1) % count,
            _ => return None,
        })
    }

    fn shows(self, row: &HomeRow) -> bool {
        match self {
            Tab::All => !row.is_login_of_an_api,
            Tab::Only(kind) => row.id.kind == kind,
        }
    }
}

/// What the runtime read for the list.
#[derive(Debug, Clone, Default)]
pub struct LoadedRows {
    pub rows: Vec<HomeRow>,
    /// The kinds of which the current directory has more files than listed.
    pub more: Vec<Kind>,
    /// Why there is no AWS profile among them.
    pub profiles_failed: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HomeList {
    pub rows: Vec<HomeRow>,
    pub more: Vec<Kind>,
    /// Until the rows are read for the first time.
    pub loading: bool,
    pub tab: Tab,
    pub search: LineInput,
    /// Whether keys edit the search.
    pub searching: bool,
    /// `None` until rows are read. While it is not shown, the first row that
    /// is shown stands in for it.
    selected: Option<RowId>,
    /// See `layout::first_shown`.
    pub first: usize,
}

impl Default for HomeList {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            more: Vec::new(),
            loading: true,
            tab: Tab::All,
            search: LineInput::default(),
            searching: false,
            selected: None,
            first: 0,
        }
    }
}

impl HomeList {
    /// The rows of the tab, whatever is searched for.
    pub fn of_tab(&self) -> impl Iterator<Item = &HomeRow> {
        self.rows.iter().filter(|row| self.tab.shows(row))
    }

    pub fn shown(&self) -> Vec<&HomeRow> {
        self.rows.iter().filter(|row| self.shows(row)).collect()
    }

    /// Whether the tab has the row, and its line every word of the search. A
    /// state is not searched for: it changes, and the row would be gone from a
    /// search that is kept.
    fn shows(&self, row: &HomeRow) -> bool {
        let (kind, name) = (row.id.kind.column(), &row.id.name);
        let connects = if row.connects() { &row.state } else { "" };
        let line = format!("{kind} {name} {connects}").to_lowercase();
        let query = self.search.as_str().to_lowercase();
        self.tab.shows(row) && query.split_whitespace().all(|word| line.contains(word))
    }

    /// The place of the selected row among the ones shown.
    pub fn selected_index(&self) -> usize {
        let is_selected = |row: &&HomeRow| Some(&row.id) == self.selected.as_ref();
        self.shown().iter().position(is_selected).unwrap_or(0)
    }

    pub fn selected_row(&self) -> Option<&HomeRow> {
        self.shown().get(self.selected_index()).copied()
    }

    pub fn select(&mut self, index: usize) {
        if let Some(row) = self.shown().get(index) {
            self.selected = Some(row.id.clone());
        }
    }

    /// Select the row that is highlighted, as a person goes on with it.
    pub fn settle(&mut self) {
        self.select(self.selected_index());
    }

    /// Stop typing into the search and keep it as a filter.
    pub fn keep_search(&mut self) {
        self.searching = false;
        self.settle();
    }

    /// Move the selection, if `key` does that.
    pub fn move_selection(&mut self, key: KeyCode) -> bool {
        let index = moved_selection(key, self.selected_index(), self.shown().len());
        index.inspect(|index| self.select(*index)).is_some()
    }

    /// The AWS profile that an action without one of its own is for: the
    /// selected one, else the first.
    pub fn nearest_profile(&self) -> Option<&HomeRow> {
        let profiles = self.selected_row().into_iter().chain(&self.rows);
        profiles.into_iter().find(|row| row.aws_profile().is_some())
    }

    pub fn opens_the_console(&self, profile: &RowId) -> bool {
        let row = self.rows.iter().find(|row| row.id == *profile);
        row.and_then(HomeRow::aws_profile)
            .is_some_and(AwsProfile::opens_the_console)
    }

    /// Take the rows that were read, for the first time or again. Once the
    /// selected one is gone, the nearest is selected: one that is shown rather
    /// than one that is not, then one of its kind, then by its place.
    pub fn load(&mut self, rows: Vec<HomeRow>, more: Vec<Kind>) {
        let before = std::mem::replace(&mut self.rows, rows);
        (self.more, self.loading) = (more, false);
        let Some(selected) = self.selected.take() else {
            return self.settle();
        };
        let place = before.iter().position(|row| row.id == selected);
        let distance = |(index, row): &(usize, &HomeRow)| {
            let other_kind = row.id.kind != selected.kind;
            let steps = index.abs_diff(place.unwrap_or_default());
            (row.id != selected, !self.shows(row), other_kind, steps)
        };
        let nearest = self.rows.iter().enumerate().min_by_key(distance);
        self.selected = nearest.map(|(_, row)| row.id.clone());
    }

    /// Select the row, with as much of the search and the tab given up as
    /// hides it. `false`, and nothing changed, for one that is not listed.
    pub fn show(&mut self, id: &RowId) -> bool {
        if !self.rows.iter().any(|row| row.id == *id) {
            return false;
        }
        self.selected = Some(id.clone());
        let is_shown = |list: &Self| list.shown().iter().any(|row| row.id == *id);
        if !is_shown(self) {
            self.search.clear();
        }
        if !is_shown(self) {
            self.tab = Tab::All;
        }
        if !is_shown(self) {
            self.tab = Tab::Only(id.kind);
        }
        true
    }
}

#[cfg(test)]
#[path = "home_list_tests.rs"]
mod tests;
