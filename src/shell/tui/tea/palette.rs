//! The home screen's command palette (`Ctrl-K` or `:`): the places and actions
//! of `palette_items`, the operations of the descriptions already on disk and
//! the explorer's history, found by a fuzzy query. Pure: the runtime reads the
//! descriptions, the history files and the audit log, and fetches nothing.

use crossterm::event::{KeyCode, KeyEvent};

use super::palette_items::{PaletteTarget, is_use_of, run_target};
use super::update::{Screen, TuiModel, UpdateResult};
use crate::domain::functions::fuzzy_match::fuzzy_score;
use crate::shell::tui::components::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

/// Candidates the runtime collects at most (operations and history).
pub const MAX_ITEMS: usize = 20_000;
/// Matches ranked and kept for one query.
pub const MAX_MATCHES: usize = 200;

/// What the runtime read for the palette.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteFiles {
    /// Operations and history entries.
    pub items: Vec<PaletteItem>,
    /// What was used before this run, newest first.
    pub used: Vec<PaletteTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    /// `aws`, `auth`, `api`, `db`, `data`, `s3`, `op`, `history`, `kurama`.
    pub kind: &'static str,
    /// `console dev`, or `dev` for the place itself.
    pub name: String,
    pub detail: String,
    /// The key that does the same without the palette, or nothing.
    pub key: &'static str,
    pub target: PaletteTarget,
    /// It is for the row its tab has selected.
    pub of_selected_row: bool,
    /// What the query is matched against, in lower case: the name, then
    /// the detail.
    haystack: String,
    /// Bytes of `haystack` before the subject (`dev`), and before the detail.
    subject_at: usize,
    name_len: usize,
}

/// What a word found within the name alone adds: the name is what was asked
/// for, the detail only narrows it.
const NAME_BONUS: i64 = 1_000;
/// What each step of [`exactness`] adds, over any number of words:
/// `console prod` is prod's, whatever is selected and however close.
const EXACT_BONUS: i64 = 1_000_000;
/// What a query that is only the verb adds on the selected row.
const VERB_ALONE_BONUS: i64 = 10 * EXACT_BONUS;

impl PaletteItem {
    /// `verb` is empty for a place.
    pub fn new(
        kind: &'static str,
        verb: &str,
        subject: &str,
        detail: &str,
        target: PaletteTarget,
    ) -> Self {
        let lead = if verb.is_empty() {
            String::new()
        } else {
            format!("{verb} ")
        };
        let lower_name = format!("{lead}{}", subject.to_lowercase());
        Self {
            kind,
            name: format!("{lead}{subject}"),
            detail: detail.to_owned(),
            key: "",
            target,
            of_selected_row: false,
            haystack: format!("{lower_name} {}", detail.to_lowercase()),
            subject_at: lead.len(),
            name_len: lower_name.len(),
        }
    }

    pub fn with_key(mut self, key: &'static str) -> Self {
        self.key = key;
        self
    }

    /// How well the words of a query match, in any order: `dev console` finds
    /// `console dev`. `None` when one of them does not.
    fn score(&self, query: &str) -> Option<i64> {
        let name = &self.haystack[..self.name_len];
        let (verb, subject) = name.split_at(self.subject_at);
        let mut score = 0;
        for word in query.split_whitespace() {
            score += fuzzy_score(word, name)
                .max(fuzzy_score(word, subject))
                .map(|score| score + NAME_BONUS)
                .or_else(|| fuzzy_score(word, &self.haystack))?;
        }
        if self.of_selected_row && query == verb.trim_end() {
            score += VERB_ALONE_BONUS;
        } else {
            score += EXACT_BONUS * exactness(query, verb.trim_end(), subject);
        }
        Some(score)
    }
}

/// How plainly `query` spells the subject out, 0 for not at all: the name as
/// it is listed, the subject alone, then with (the start of) the verb before
/// or after it. The `./` of a file found here can be left out.
fn exactness(query: &str, verb: &str, subject: &str) -> i64 {
    let grade = |subject: &str| {
        let is_with_verb = |parts: Option<(&str, &str)>| {
            parts.is_some_and(|(word, rest)| verb.starts_with(word) && rest.trim() == subject)
        };
        let verb_first = query.split_once(' ');
        let verb_last = query.rsplit_once(' ').map(|(rest, word)| (word, rest));
        if query == subject {
            if verb.is_empty() { 4 } else { 3 }
        } else if is_with_verb(verb_first) {
            if query.starts_with(verb) { 4 } else { 2 }
        } else {
            i64::from(is_with_verb(verb_last))
        }
    };
    let without_dot = subject.strip_prefix("./").map_or(0, grade);
    (2 * grade(subject)).max(2 * without_dot - 1)
}

/// What the palette was opened to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteScope {
    Everything,
    /// The providers kurama can set up, and nothing else.
    Providers,
}

/// The open palette: its candidates, the query, the ranked matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette {
    pub scope: PaletteScope,
    pub items: Vec<PaletteItem>,
    pub input: LineInput,
    /// Indices into `items`, best first.
    pub matches: Vec<usize>,
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    /// Indices into `items` of what was used, newest first.
    pub recent: Vec<usize>,
    /// What was used since kurama started, newest first.
    used: Vec<PaletteTarget>,
}

impl Palette {
    pub fn new(scope: PaletteScope, items: Vec<PaletteItem>, used: Vec<PaletteTarget>) -> Self {
        let mut palette = Self {
            scope,
            items,
            input: LineInput::default(),
            matches: Vec::new(),
            selected: 0,
            first: 0,
            recent: Vec::new(),
            used,
        };
        palette.add(PaletteFiles::default());
        palette
    }

    /// Add what was read from disk.
    pub fn add(&mut self, files: PaletteFiles) {
        self.items.extend(files.items);
        self.used.extend(files.used);
        self.recent.clear();
        for used in &self.used {
            let found = self
                .items
                .iter()
                .position(|item| is_use_of(&item.target, used));
            if let Some(index) = found
                && !self.recent.contains(&index)
            {
                self.recent.push(index);
            }
        }
        self.rank();
    }

    /// Without a query: what was used before, then everything in its order.
    fn rank(&mut self) {
        let query = self.input.as_str().trim().to_lowercase();
        self.matches = if query.is_empty() {
            let rest = (0..self.items.len()).filter(|index| !self.recent.contains(index));
            let recent = self.recent.iter().copied();
            recent.chain(rest).take(MAX_MATCHES).collect()
        } else {
            rank(&self.items, &query)
        };
        self.selected = 0;
    }

    pub fn selected_item(&self) -> Option<&PaletteItem> {
        self.items.get(*self.matches.get(self.selected)?)
    }
}

/// The best [`MAX_MATCHES`] items for a query in lower case, best first; ties
/// keep the items' order.
pub fn rank(items: &[PaletteItem], query: &str) -> Vec<usize> {
    let mut scored: Vec<(i64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| Some((item.score(query)?, index)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.truncate(MAX_MATCHES);
    scored.into_iter().map(|(_, index)| index).collect()
}

/// A key on the open palette.
pub fn update_palette_key(mut model: TuiModel, key: KeyEvent) -> UpdateResult {
    let Some(palette) = model.palette.as_mut() else {
        return UpdateResult::no_effect(model);
    };
    match key.code {
        KeyCode::Esc => model.palette = None,
        KeyCode::Enter => {
            if let Some(item) = palette.selected_item() {
                let target = item.target.clone();
                let palette = model.palette.take();
                let mut result = run_target(model, target);
                if let Screen::AddProvider(dialog) = &mut result.model.screen {
                    dialog.chosen_in = palette;
                }
                return result;
            }
        }
        KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
            if let Some(index) = moved_selection(key.code, palette.selected, palette.matches.len())
            {
                palette.selected = index;
            }
        }
        _ => {
            if palette.input.handle_key(key) {
                palette.rank();
            }
        }
    }
    UpdateResult::no_effect(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::tea::palette_items::Place;
    use crate::shell::tui::tea::sources::Tab;

    fn op(api: &str, id: &str) -> PaletteItem {
        let row = Place::Row {
            tab: Tab::Api,
            name: id.into(),
        };
        let detail = format!("{api}  GET /{id}");
        PaletteItem::new("op", "", id, &detail, PaletteTarget::Show(row))
    }

    #[test]
    fn the_query_ranks_the_closest_names_first_and_the_matches_are_bounded() {
        let items = vec![op("pets", "owners/list-pets"), op("pets", "pets/get")];
        let names = |query| -> Vec<String> {
            rank(&items, query)
                .into_iter()
                .map(|index| items[index].name.clone())
                .collect()
        };
        assert_eq!(names("pets/get"), ["pets/get"]);
        assert_eq!(names("pg"), ["pets/get", "owners/list-pets"]);
        assert!(names("zzz").is_empty());
        // Both have p-e-t-g-e-t, but only one in its name.
        let items = vec![op("pets", "pets/list"), op("pets", "pets/get")];
        assert_eq!(rank(&items, "petget")[0], 1);

        let many: Vec<_> = (0..MAX_MATCHES * 3)
            .map(|index| op("pets", &format!("op{index}")))
            .collect();
        assert_eq!(rank(&many, "op").len(), MAX_MATCHES);
    }

    /// The words come in any order, and an action is found by its verb or by
    /// what it is done to.
    #[test]
    fn words_match_in_any_order_and_the_whole_subject_wins() {
        let item = |verb, subject| {
            let place = PaletteTarget::Show(Place::Profile(String::new()));
            PaletteItem::new("aws", verb, subject, "in the browser", place)
        };
        let items = [
            item("", "dev-tools"),
            item("console", "dev-tools"),
            item("", "dev"),
            item("console", "dev"),
        ];
        let first = |query| {
            let ranked = rank(&items, query);
            (items[ranked[0]].name.as_str(), ranked.len())
        };
        assert_eq!(first("dev"), ("dev", 4));
        assert_eq!(first("dev-tools"), ("dev-tools", 2));
        for query in ["console dev", "dev console", "con dev", "dev  con"] {
            assert_eq!(first(query).0, "console dev", "{query}");
        }
        assert_eq!(first("console dev-t").0, "console dev-tools");
        // One word in the detail does not hide the name in the other.
        assert_eq!(first("browser tools").1, 2);
        assert!(rank(&items, "console prod").is_empty());
    }

    /// The selected row comes first among equals, never before a name that is
    /// spelled out. A verb alone is for it.
    #[test]
    fn the_selected_row_gives_way_to_a_name_and_takes_a_verb_alone() {
        let item = |verb, subject, of_selected_row| {
            let place = PaletteTarget::Show(Place::Profile(String::new()));
            PaletteItem {
                of_selected_row,
                ..PaletteItem::new("aws", verb, subject, "in the browser", place)
            }
        };
        let items = [
            item("console", "prod-eu", true),
            item("s3", "prod-eu", true),
            item("tab", "s3", false),
            item("console", "prod", false),
            item("console", "ct prod", false),
        ];
        let first = |query| items[rank(&items, query)[0]].name.as_str();
        assert_eq!(first("console pro"), "console prod-eu");
        assert_eq!(first("console prod"), "console prod");
        assert_eq!(first("prod console"), "console prod");
        assert_eq!(first("console ct prod"), "console ct prod");
        assert_eq!(first("console"), "console prod-eu");
        assert_eq!(first("s3"), "s3 prod-eu");
        assert_eq!(first("tab s3"), "tab s3");
    }

    /// Names that hold a verb, or differ from another by a `./` or an ending.
    #[test]
    fn the_plainest_spelling_of_a_name_wins() {
        let first = |names: &[(&str, &str)], query: &str| {
            let place = PaletteTarget::Show(Place::Profile(String::new()));
            let items: Vec<_> = names
                .iter()
                .map(|(verb, subject)| PaletteItem::new("", verb, subject, "", place.clone()))
                .collect();
            items[rank(&items, query)[0]].name.clone()
        };
        let profiles = [
            ("assume", "dev"),
            ("", "a dev"),
            ("s3", "console"),
            ("console", "s3"),
        ];
        assert_eq!(first(&profiles, "a dev"), "a dev");
        assert_eq!(first(&profiles, "assume dev"), "assume dev");
        assert_eq!(first(&profiles, "console s3"), "console s3");
        let files = [
            ("open", "./app.sqlite3"),
            ("open", "./app.sqlite"),
            ("open", "app.sqlite"),
        ];
        assert_eq!(first(&files[..2], "open app.sqlite"), "open ./app.sqlite");
        assert_eq!(first(&files[..2], "app.sqlite"), "open ./app.sqlite");
        assert_eq!(first(&files, "open app.sqlite"), "open app.sqlite");
        assert_eq!(first(&files, "open ./app.sqlite"), "open ./app.sqlite");
    }

    /// Thousands of operations: one keystroke ranks them all. The bound is
    /// generous for a debug build on a loaded machine; a ranking that went
    /// quadratic would take seconds.
    #[test]
    fn ranking_ten_thousand_operations_takes_well_under_a_frame_budget() {
        let items: Vec<_> = (0..10_000)
            .map(|index| op("github", &format!("repos/list-issues-{index}")))
            .collect();
        let started = std::time::Instant::now();
        for query in ["r", "re", "rep", "repos/li", "issues-99"] {
            rank(&items, query);
        }
        let per_query = started.elapsed() / 5;
        assert!(
            per_query < std::time::Duration::from_millis(250),
            "{per_query:?} per query"
        );
    }
}
