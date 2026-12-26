//! State and keys of the activity monitor (`kurama audit --watch`): the audit log's entries, newest first, the search that narrows them, the selected one, what a key does, and the command that makes a call again. Pure: the runtime reads the log and runs the copy.

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::domain::functions::audit::{AD_HOC, clients_by_call, search_text};
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::types::audit::{AuditEntry, AuditLog};
use crate::shell::tui::clicks::ClickTarget;
use crate::shell::tui::components::line_input::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

/// Which side has the keys; on a compact terminal it is the side on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    List,
    Detail,
}

#[derive(Debug, Clone, Default)]
pub struct ActivityModel {
    /// Every entry of the log, newest first.
    pub entries: Vec<AuditEntry>,
    /// The MCP client of each call id.
    pub clients: HashMap<String, String>,
    /// Lines of the log that are no entry.
    pub unreadable: usize,
    pub search: LineInput,
    /// The search takes the keys.
    pub searching: bool,
    /// The entries that have every word of the search.
    pub shown: Vec<usize>,
    /// The selected one of them. At 0 it follows the newest one as calls
    /// arrive; anywhere else it stays on the entry it selects.
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    /// The log has been read once.
    pub loaded: bool,
    /// Why the last read failed; the entries of the read before stay.
    pub read_error: Option<String>,
    pub focus: Focus,
    /// One line in the header until the next key.
    pub notice: Option<String>,
    pub should_exit: bool,
}

#[derive(Debug)]
pub enum ActivityMessage {
    Key(KeyEvent),
    Clicked(ClickTarget),
    Read(Result<AuditLog, String>),
    /// The command copied, or why it was not.
    Copied(Result<String, String>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ActivityEffect {
    CopyToClipboard { text: String },
}

impl ActivityModel {
    pub fn selected_entry(&self) -> Option<&AuditEntry> {
        self.entries.get(*self.shown.get(self.selected)?)
    }

    /// The MCP client whose call made the entry.
    pub fn client_of(&self, entry: &AuditEntry) -> Option<&str> {
        let client = self.clients.get(entry.call_id.as_ref()?)?;
        Some(client)
    }

    fn apply_search(&mut self) {
        let query = self.search.as_str().to_lowercase();
        let has_every_word = |entry: &AuditEntry| {
            let text = search_text(entry, self.client_of(entry));
            query.split_whitespace().all(|word| text.contains(word))
        };
        let numbered = self.entries.iter().enumerate();
        self.shown = numbered
            .filter(|(_, entry)| has_every_word(entry))
            .map(|(index, _)| index)
            .collect();
    }

    /// Every entry again, with the selected one among its neighbours.
    fn close_search(&mut self) {
        self.selected = self.shown.get(self.selected).copied().unwrap_or(0);
        self.searching = false;
        self.search.clear();
        self.apply_search();
    }
}

/// The command a person runs to make the call of an entry again. A template with missing parameters cannot safely be copied for execution.
pub fn rerun_command(entry: &AuditEntry) -> Option<String> {
    if entry.target == AD_HOC {
        return None;
    }
    let target = shell_quote(&entry.target);
    match entry.command.as_str() {
        "api" => {
            let (method, path) = (entry.method.as_deref()?, entry.route.as_deref()?);
            if path.contains(['{', '}']) || method == "OTHER" {
                return None;
            }
            let method = if method == "GET" {
                String::new()
            } else {
                format!(" -X {}", shell_quote(method))
            };
            Some(format!("kurama api {target}{method} {}", shell_quote(path)))
        }
        "exec" => Some(format!(
            "kurama exec {target} -- {}",
            shell_quote(entry.program.as_deref()?)
        )),
        command @ ("env" | "token" | "db" | "s3") => Some(format!("kurama {command} {target}")),
        _ => None,
    }
}

pub fn update(model: &mut ActivityModel, message: ActivityMessage) -> Vec<ActivityEffect> {
    let effects = apply(model, message);
    // See `layout::first_shown`.
    model.first = model.first.min(model.selected);
    effects
}

fn apply(model: &mut ActivityModel, message: ActivityMessage) -> Vec<ActivityEffect> {
    match message {
        ActivityMessage::Key(key) => update_key(model, key),
        ActivityMessage::Clicked(ClickTarget::Wheel { arrow, .. }) => {
            model.focus = Focus::List;
            update_key(model, arrow.into())
        }
        ActivityMessage::Clicked(target) => {
            if let ClickTarget::Row { row, first } = target {
                model.notice = None;
                model.searching = false;
                (model.selected, model.first) = (row, first);
                model.focus = Focus::List;
            }
            Vec::new()
        }
        ActivityMessage::Read(Ok(log)) => {
            let kept = model
                .selected_entry()
                .filter(|_| model.selected > 0)
                .cloned();
            model.entries = log.entries;
            model.entries.reverse();
            model.clients = clients_by_call(&model.entries);
            model.unreadable = log.unreadable;
            model.apply_search();
            model.selected = match kept {
                Some(kept) => model
                    .shown
                    .iter()
                    .position(|index| model.entries[*index] == kept)
                    .unwrap_or(model.selected),
                None => 0,
            }
            .min(model.shown.len().saturating_sub(1));
            if model.selected_entry().is_none() {
                model.focus = Focus::List;
            }
            model.loaded = true;
            model.read_error = None;
            Vec::new()
        }
        ActivityMessage::Read(Err(error)) => {
            model.loaded = true;
            model.read_error = Some(error);
            Vec::new()
        }
        ActivityMessage::Copied(result) => {
            model.notice = Some(match result {
                Ok(text) => format!("Copied: {text}"),
                Err(error) => format!("Could not copy: {error}"),
            });
            Vec::new()
        }
    }
}

fn update_key(model: &mut ActivityModel, key: KeyEvent) -> Vec<ActivityEffect> {
    model.notice = None;
    let is_ctrl_c = key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL;
    if is_ctrl_c || (key.code == KeyCode::Char('q') && !model.searching) {
        model.should_exit = true;
        return Vec::new();
    }
    if model.searching {
        update_search(model, key);
        return Vec::new();
    }
    if let Some(index) = moved_selection(key.code, model.selected, model.shown.len()) {
        model.selected = index;
        return Vec::new();
    }
    match key.code {
        KeyCode::Char('/') if !model.entries.is_empty() => {
            (model.searching, model.focus) = (true, Focus::List);
        }
        KeyCode::Esc if model.focus == Focus::List => model.close_search(),
        KeyCode::Enter if model.selected_entry().is_some() => model.focus = Focus::Detail,
        KeyCode::Esc => model.focus = Focus::List,
        KeyCode::Char('y') => {
            if let Some(entry) = model.selected_entry() {
                match rerun_command(entry) {
                    Some(text) => return vec![ActivityEffect::CopyToClipboard { text }],
                    None => {
                        model.notice =
                            Some("This entry does not name a call to make again".to_owned())
                    }
                }
            }
        }
        _ => {}
    }
    Vec::new()
}

fn update_search(model: &mut ActivityModel, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => model.close_search(),
        KeyCode::Enter => model.searching = false,
        KeyCode::Up | KeyCode::Down => {
            model.selected =
                moved_selection(key.code, model.selected, model.shown.len()).unwrap_or(0);
        }
        _ if model.search.handle_key(key) => {
            model.selected = 0;
            model.apply_search();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyEventState};

    fn entry(second: i64, path: &str) -> AuditEntry {
        AuditEntry {
            time: crate::domain::types::Timestamp::from_timestamp(1_800_000_000 + second, 0)
                .unwrap(),
            command: "api".into(),
            target: "pets".into(),
            agent: true,
            method: Some("GET".into()),
            route: Some(path.into()),
            status: Some(200),
            program: None,
            sql_sha256: None,
            exit_code: Some(0),
            error_code: None,
            duration_ms: 5,
            request_id: None,
            decision: None,
            caller_uid: None,
            client: None,
            call_id: None,
            approval: None,
        }
    }

    fn key(code: KeyCode) -> ActivityMessage {
        ActivityMessage::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })
    }

    fn read(entries: Vec<AuditEntry>) -> ActivityMessage {
        ActivityMessage::Read(Ok(AuditLog {
            entries,
            unreadable: 0,
        }))
    }

    fn paths(model: &ActivityModel) -> Vec<&str> {
        model
            .entries
            .iter()
            .map(|entry| entry.route.as_deref().unwrap())
            .collect()
    }

    #[test]
    fn the_newest_call_is_first_and_selected_as_calls_arrive() {
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![entry(1, "/a"), entry(2, "/b")]));
        assert!(model.loaded);
        assert_eq!(paths(&model), ["/b", "/a"]);
        assert_eq!(model.selected, 0);
        update(
            &mut model,
            read(vec![entry(1, "/a"), entry(2, "/b"), entry(3, "/c")]),
        );
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/c"));
    }

    #[test]
    fn a_selection_below_the_newest_stays_on_its_entry() {
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![entry(1, "/a"), entry(2, "/b")]));
        update(&mut model, key(KeyCode::Down));
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/a"));
        update(
            &mut model,
            read(vec![entry(1, "/a"), entry(2, "/b"), entry(3, "/c")]),
        );
        assert_eq!(model.selected, 2);
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/a"));
        // A rotation dropped it: the selection stays in the list.
        update(&mut model, read(vec![entry(3, "/c")]));
        assert_eq!(model.selected, 0);
    }

    #[test]
    fn a_failed_read_keeps_the_entries_it_had() {
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![entry(1, "/a")]));
        update(&mut model, ActivityMessage::Read(Err("denied".into())));
        assert_eq!(model.read_error.as_deref(), Some("denied"));
        assert_eq!(paths(&model), ["/a"]);
        update(&mut model, read(vec![entry(1, "/a")]));
        assert_eq!(model.read_error, None);
    }

    #[test]
    fn y_copies_the_command_under_the_apis_base_path() {
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![entry(1, "/pets")]));
        assert_eq!(
            update(&mut model, key(KeyCode::Char('y'))),
            [ActivityEffect::CopyToClipboard {
                text: "kurama api pets /pets".into()
            }]
        );
        update(
            &mut model,
            ActivityMessage::Copied(Ok("kurama api pets /pets".into())),
        );
        assert_eq!(
            model.notice.as_deref(),
            Some("Copied: kurama api pets /pets")
        );
        update(&mut model, key(KeyCode::Down));
        assert_eq!(model.notice, None, "a key clears the notice");
        let no_request = AuditEntry {
            method: None,
            route: None,
            ..entry(2, "/")
        };
        update(&mut model, read(vec![no_request]));
        assert!(update(&mut model, key(KeyCode::Char('y'))).is_empty());
        assert!(model.notice.is_some());
    }

    #[test]
    fn enter_shows_the_details_esc_the_list_and_q_quits() {
        let mut model = ActivityModel::default();
        update(&mut model, key(KeyCode::Enter));
        assert_eq!(model.focus, Focus::List, "nothing to show");
        update(&mut model, read(vec![entry(1, "/a")]));
        update(&mut model, key(KeyCode::Enter));
        assert_eq!(model.focus, Focus::Detail);
        update(&mut model, key(KeyCode::Esc));
        assert_eq!(model.focus, Focus::List);
        assert!(!model.should_exit);
        update(&mut model, key(KeyCode::Char('q')));
        assert!(model.should_exit);
    }

    fn typed(model: &mut ActivityModel, text: &str) {
        update(model, key(KeyCode::Char('/')));
        for ch in text.chars() {
            update(model, key(KeyCode::Char(ch)));
        }
    }

    /// Who, what became of it and the target: each word narrows further.
    #[test]
    fn a_search_shows_the_entries_that_have_every_word() {
        let refused = AuditEntry {
            exit_code: Some(3),
            error_code: Some("AGENT_POLICY_DENIED".into()),
            ..entry(2, "/b")
        };
        let of_a_person = AuditEntry {
            agent: false,
            ..entry(3, "/c")
        };
        let mut model = ActivityModel::default();
        update(
            &mut model,
            read(vec![entry(1, "/a"), refused, of_a_person, entry(4, "/d")]),
        );
        let shown = |model: &ActivityModel| {
            let paths = paths(model);
            let shown = model.shown.iter().map(|index| paths[*index]);
            shown.collect::<Vec<_>>().concat()
        };
        assert_eq!(shown(&model), "/d/c/b/a");
        for (text, found) in [
            ("agent", "/d/b/a"),
            ("Person", "/c"),
            ("refused", "/b"),
            ("agent ok /a", "/a"),
            ("refused person", ""),
        ] {
            typed(&mut model, text);
            assert_eq!(shown(&model), found, "{text}");
            assert!(!model.should_exit, "{text}");
            update(&mut model, key(KeyCode::Esc));
            assert_eq!(shown(&model), "/d/c/b/a", "{text}");
        }
        // The entry that was found is selected where it is among all.
        typed(&mut model, "refused");
        update(&mut model, key(KeyCode::Esc));
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/b"));
        // Enter keeps it for what arrives later, and Esc clears it.
        typed(&mut model, "person");
        update(&mut model, key(KeyCode::Enter));
        update(&mut model, read(vec![entry(1, "/a"), entry(2, "/b")]));
        assert_eq!((shown(&model).as_str(), model.selected_entry()), ("", None));
        update(&mut model, key(KeyCode::Enter));
        assert_eq!(model.focus, Focus::List, "nothing to show");
        update(&mut model, key(KeyCode::Esc));
        assert_eq!(shown(&model), "/b/a");
    }

    /// The client is on the decision, the refusal on the entry of the command.
    #[test]
    fn a_client_and_an_outcome_find_the_command_of_its_call() {
        let of_a_call = |second, path| AuditEntry {
            call_id: Some("mcp-1".into()),
            ..entry(second, path)
        };
        let decision = AuditEntry {
            command: "mcp".into(),
            client: Some("reader".into()),
            ..of_a_call(1, "/a")
        };
        let refused = AuditEntry {
            error_code: Some("AGENT_POLICY_DENIED".into()),
            ..of_a_call(2, "/b")
        };
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![decision, refused, entry(3, "/c")]));
        typed(&mut model, "reader refused");
        assert_eq!(model.shown.len(), 1);
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/b"));
        // The decision moves out of the log; the selection stays.
        update(&mut model, key(KeyCode::Esc));
        assert_eq!(model.selected, 1);
        let kept = model.entries[1].clone();
        update(&mut model, read(vec![kept, entry(3, "/c"), entry(4, "/d")]));
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/b"));
    }

    /// The log moved away under the details of the only call that was found.
    #[test]
    fn details_of_a_call_that_is_gone_give_way_to_the_list() {
        let mut model = ActivityModel::default();
        update(&mut model, read(vec![entry(1, "/a")]));
        typed(&mut model, "/a");
        update(&mut model, key(KeyCode::Enter));
        update(&mut model, key(KeyCode::Enter));
        assert_eq!(model.focus, Focus::Detail);
        update(&mut model, read(vec![entry(2, "/b")]));
        assert_eq!(model.focus, Focus::List);
        update(&mut model, key(KeyCode::Esc));
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/b"));
    }

    /// The selection is on an entry, not on a place in what is shown.
    #[test]
    fn a_selection_stays_on_its_entry_in_a_kept_search() {
        let of_a_person = |second, path| AuditEntry {
            agent: false,
            ..entry(second, path)
        };
        let mut model = ActivityModel::default();
        let mut log = vec![entry(1, "/a"), of_a_person(2, "/b"), entry(3, "/c")];
        update(&mut model, read(log.clone()));
        typed(&mut model, "agent");
        update(&mut model, key(KeyCode::Down));
        update(&mut model, key(KeyCode::Enter));
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/a"));
        log.push(of_a_person(4, "/d"));
        log.push(entry(5, "/e"));
        update(&mut model, read(log));
        assert_eq!(model.selected, 2);
        assert_eq!(model.selected_entry().unwrap().route.as_deref(), Some("/a"));
    }

    #[rstest::rstest]
    #[case("GET", "/pets", "kurama api pets /pets")]
    #[case("DELETE", "/pets", "kurama api pets -X DELETE /pets")]
    fn a_static_route_is_relative_to_the_api(
        #[case] method: &str,
        #[case] path: &str,
        #[case] command: &str,
    ) {
        let entry = AuditEntry {
            method: Some(method.into()),
            ..entry(1, path)
        };
        assert_eq!(rerun_command(&entry).as_deref(), Some(command));
    }

    #[test]
    fn an_unfilled_route_cannot_be_copied() {
        assert_eq!(rerun_command(&entry(1, "/pets/{id}")), None);
    }

    #[test]
    fn exec_and_db_are_made_again_without_what_the_entry_does_not_keep() {
        let exec = AuditEntry {
            command: "exec".into(),
            target: "dev".into(),
            method: None,
            route: None,
            program: Some("aws".into()),
            ..entry(1, "/")
        };
        assert_eq!(
            rerun_command(&exec).as_deref(),
            Some("kurama exec dev -- aws")
        );
        let mut db = AuditEntry {
            command: "db".into(),
            target: "my app".into(),
            method: None,
            route: None,
            ..entry(1, "/")
        };
        assert_eq!(rerun_command(&db).as_deref(), Some("kurama db 'my app'"));
        db.command = "s3".into();
        assert_eq!(rerun_command(&db).as_deref(), Some("kurama s3 'my app'"));
        let no_request = AuditEntry {
            method: None,
            route: None,
            ..entry(1, "/")
        };
        assert_eq!(rerun_command(&no_request), None);
        let data = AuditEntry {
            command: "data".into(),
            ..entry(1, "/")
        };
        assert_eq!(rerun_command(&data), None);
    }
}
