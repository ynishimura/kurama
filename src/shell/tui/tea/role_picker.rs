//! The searchable list of the roles a person can use, several of which can be marked. It is used while it still grows: roles are only added at its end. Pure.

use std::collections::BTreeSet;

use crossterm::event::{KeyCode, KeyEvent};

use crate::domain::types::portal_role::{PortalAccount, PortalRole};
use crate::shell::tui::components::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

/// Accounts whose roles are asked for at once: the first ones are there soon,
/// and IAM Identity Center refuses many at a time.
const BATCH: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolePicker {
    roles: Vec<PortalRole>,
    /// Indices into `roles`.
    marked: BTreeSet<usize>,
    pub search: LineInput,
    /// Of the roles the search finds.
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    /// The accounts whose roles are not read yet.
    pub unread: Vec<PortalAccount>,
    /// Why there are no roles of an account: one for each that was not read.
    pub failures: Vec<String>,
}

impl RolePicker {
    pub fn of_accounts(unread: Vec<PortalAccount>) -> Self {
        Self {
            unread,
            ..Self::default()
        }
    }

    /// The accounts to read next.
    pub fn next_batch(&self) -> &[PortalAccount] {
        &self.unread[..self.unread.len().min(BATCH)]
    }

    /// What reading `next_batch` gave.
    pub fn add_batch(&mut self, roles: Vec<PortalRole>, failures: Vec<String>) {
        self.unread.drain(..self.unread.len().min(BATCH));
        self.roles.extend(roles);
        self.failures.extend(failures);
    }

    pub fn count(&self) -> usize {
        self.roles.len()
    }

    pub fn marked_count(&self) -> usize {
        self.marked.len()
    }

    /// Every role was read, and there is one: nothing to choose.
    pub fn has_one_alone(&self) -> bool {
        self.count() == 1 && self.unread.is_empty() && self.failures.is_empty()
    }

    /// The roles the search finds, and whether each is marked.
    pub fn found(&self) -> Vec<(&PortalRole, bool)> {
        let with_mark = |index: usize| (&self.roles[index], self.marked.contains(&index));
        self.found_indices().into_iter().map(with_mark).collect()
    }

    fn found_indices(&self) -> Vec<usize> {
        let query = self.search.as_str().to_lowercase();
        let is_found = |role: &PortalRole| {
            let PortalAccount { id, name } = &role.account;
            let line = format!("{name} {} {id}", role.name).to_lowercase();
            query.split_whitespace().all(|word| line.contains(word))
        };
        let found = self.roles.iter().enumerate();
        found
            .filter(|(_, role)| is_found(role))
            .map(|(index, _)| index)
            .collect()
    }

    /// The marked roles, or the selected one where none is marked.
    pub fn chosen(&self) -> Vec<PortalRole> {
        let selected = self.found_indices().get(self.selected).copied();
        let chosen: Vec<usize> = match self.marked.len() {
            0 => selected.into_iter().collect(),
            _ => self.marked.iter().copied().collect(),
        };
        chosen
            .into_iter()
            .map(|index| self.roles[index].clone())
            .collect()
    }

    /// Any key but Enter and Esc. Space belongs to the search: names have some.
    pub fn update_key(&mut self, key: KeyEvent) {
        let found = self.found_indices();
        match key.code {
            KeyCode::Tab => {
                if let Some(index) = found.get(self.selected)
                    && !self.marked.remove(index)
                {
                    self.marked.insert(*index);
                }
            }
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                if let Some(index) = moved_selection(key.code, self.selected, found.len()) {
                    self.selected = index;
                    self.first = self.first.min(index);
                }
            }
            _ => {
                if self.search.handle_key(key) {
                    (self.selected, self.first) = (0, 0);
                }
            }
        }
    }

    pub fn clear_search(&mut self) {
        self.search.clear();
        (self.selected, self.first) = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(number: usize) -> PortalAccount {
        PortalAccount {
            id: format!("{number:012}"),
            name: format!("Team {number}"),
        }
    }

    fn roles(numbers: std::ops::RangeInclusive<usize>) -> Vec<PortalRole> {
        let of = |number| {
            ["Admin", "Reader"].map(|name| PortalRole {
                account: account(number),
                name: name.into(),
            })
        };
        numbers.flat_map(of).collect()
    }

    fn picker(accounts: std::ops::RangeInclusive<usize>) -> RolePicker {
        RolePicker {
            roles: roles(accounts),
            ..RolePicker::default()
        }
    }

    fn typed(mut picker: RolePicker, text: &str) -> RolePicker {
        for letter in text.chars() {
            picker.update_key(KeyCode::Char(letter).into());
        }
        picker
    }

    fn names(roles: Vec<PortalRole>) -> Vec<String> {
        let name = |role: PortalRole| format!("{}/{}", role.account.name, role.name);
        roles.into_iter().map(name).collect()
    }

    #[test]
    fn what_is_typed_finds_an_account_a_role_or_a_number() {
        for (query, found) in [
            ("team 3", 2),
            ("reader", 4),
            ("Team 3 adm", 1),
            ("adm team", 4),
            ("000000000002", 2),
            ("nothing", 0),
        ] {
            assert_eq!(typed(picker(1..=4), query).found().len(), found, "{query}");
        }
        assert!(typed(picker(1..=4), "nothing").chosen().is_empty());
    }

    #[test]
    fn marks_stay_while_the_search_and_the_list_change() {
        let mut picker = typed(picker(1..=2), "team 2 reader");
        assert_eq!(picker.marked_count(), 0);
        picker.update_key(KeyCode::Tab.into());
        assert_eq!(names(picker.chosen()), ["Team 2/Reader"]);
        picker.clear_search();
        picker.update_key(KeyCode::Tab.into());
        picker.add_batch(roles(3..=3), vec![]);
        assert_eq!(picker.marked_count(), 2);
        // Not the selected one: some are marked.
        picker.update_key(KeyCode::Down.into());
        assert_eq!(names(picker.chosen()), ["Team 1/Admin", "Team 2/Reader"]);
        picker.update_key(KeyCode::Up.into());
        picker.update_key(KeyCode::Tab.into());
        assert_eq!(names(picker.chosen()), ["Team 2/Reader"]);
    }

    #[test]
    fn the_roles_come_a_few_accounts_at_a_time() {
        let mut picker = RolePicker::of_accounts((1..=7).map(account).collect());
        assert_eq!(picker.next_batch().len(), 5);
        let refused = vec!["refused".to_owned(); 4];
        picker.add_batch(roles(1..=1)[..1].to_vec(), refused);
        assert_eq!(picker.next_batch(), [account(6), account(7)]);
        picker.add_batch(vec![], vec!["ended".into()]);
        assert!(picker.next_batch().is_empty());
        assert_eq!(picker.failures.len(), 5);
        // An account could not be read: there may be more to choose from.
        assert!(!picker.has_one_alone());
        picker.failures.clear();
        assert!(picker.has_one_alone());
    }
}
