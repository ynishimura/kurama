//! Tests for the keys of the home screen's list.

use super::*;
use crate::shell::tui::tea::home_list::Tab;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::rows::Kind;
use crate::shell::tui::tea::update::tea_update;
use crate::shell::tui::testing::fixtures::{self, at};

fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
    tea_update(model, TuiMessage::Key(code.into()))
}

fn type_text(model: TuiModel, text: &str) -> TuiModel {
    let typed = text.chars().map(KeyCode::Char);
    typed.fold(model, |model, key| press(model, key).model)
}

fn selected(model: &TuiModel) -> &str {
    &model.list.selected_row().unwrap().id.name
}

/// Where Enter leads on this row of `loaded`.
fn enter(kind: Kind, name: &str) -> UpdateResult {
    press(at(fixtures::loaded(), kind, name), KeyCode::Enter)
}

fn commands(lines: &[&str]) -> Option<Handoff> {
    let words = |line: &&str| line.split(' ').map(str::to_owned).collect();
    Some(Handoff::Run(lines.iter().map(words).collect()))
}

#[test]
fn enter_leaves_for_the_use_of_the_row() {
    for (kind, name, expected) in [
        (Kind::Api, "github", vec!["api github"]),
        // Its login is missing.
        (Kind::Api, "notes", vec!["login notes", "api notes"]),
        (Kind::Auth, "notes", vec!["login notes"]),
        (Kind::Db, "app", vec!["db app"]),
        (Kind::S3, "assets", vec!["s3 assets"]),
        (
            Kind::Data,
            "./orders.csv",
            vec!["data ./orders.csv --explore"],
        ),
    ] {
        let result = enter(kind, name);
        assert_eq!(result.model.handoff, commands(&expected), "{name}");
        assert!(result.model.should_exit, "{name}");
        assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));
        assert_eq!(result.model.screen, Screen::Home, "{name}");
    }
}

/// The login first; how to call it is on the screen that opens after it.
#[test]
fn enter_on_an_api_without_a_description_logs_in_and_then_says_how_to_call_it() {
    let mut model = fixtures::signed_out_api();
    let then = "Call it: kurama api notes /<path>".to_owned();
    let row = model.list.rows.iter_mut();
    let row = row
        .into_iter()
        .find(|row| row.id == RowId::new(Kind::Api, "notes"));
    row.unwrap().enter = Enter::LogIn {
        source: "notes".into(),
        then: then.clone(),
    };
    let result = press(model.clone(), KeyCode::Enter);
    assert_eq!(result.model.handoff, commands(&["login notes"]));
    assert_eq!(result.model.screen, Screen::Explanation(then));

    // While a console opens nothing leaves, and nothing is said of a login.
    model.opening = fixtures::opening_console().opening;
    let result = press(model, KeyCode::Enter);
    assert_eq!(result.model.handoff, None);
    assert_eq!(result.model.screen, Screen::Home);
    assert!(result.model.notice.unwrap().starts_with("Esc first"));
}

#[test]
fn enter_with_nothing_to_run_says_why_until_it_is_closed() {
    let result = press(fixtures::api_tab(), KeyCode::Enter);
    assert_eq!(result.model.handoff, None);
    assert!(!result.model.should_exit);
    let explained = Screen::Explanation(
        "Call it: kurama api internal /<path> (it has no description to explore)".into(),
    );
    assert_eq!(result.model.screen, explained);
    let model = press(result.model, KeyCode::Up).model;
    assert_eq!(model.screen, explained);
    for key in [KeyCode::Enter, KeyCode::Esc, KeyCode::Char('q')] {
        let closed = press(model.clone(), key);
        assert_eq!(closed.model.screen, Screen::Home);
        assert!(!closed.model.should_exit, "{key}");
        // What it said to do elsewhere may be done by now.
        assert!(matches!(closed.effects.as_slice(), [TuiEffect::LoadRows]));
    }
}

#[test]
fn enter_connects_a_row_that_is_not_there_yet() {
    let model = fixtures::nothing_configured();
    let result = press(model.clone(), KeyCode::Enter);
    let how = Screen::Explanation(HOW_TO_CONNECT_AWS.into());
    assert_eq!(result.model.screen, how);
    let result = press(at(model, Kind::Api, "linear"), KeyCode::Enter);
    assert!(matches!(result.model.screen, Screen::AddProvider(_)));
}

/// `r`, `c`, `o` and `s` are for an AWS profile; `a` is for every row.
#[test]
fn the_letters_of_a_profile_do_nothing_on_another_row() {
    let changes = |model: TuiModel, letter| {
        let mode = model.mode.clone();
        let result = press(model, KeyCode::Char(letter));
        let after = &result.model;
        after.mode != mode || !result.effects.is_empty() || after.handoff.is_some()
    };
    let profile = at(fixtures::loaded(), Kind::Aws, "dev");
    for letter in ['r', 'c', 'o', 's'] {
        assert!(changes(profile.clone(), letter), "{letter}");
        for (kind, name) in [
            (Kind::Api, "github"),
            (Kind::Db, "app"),
            (Kind::Api, "linear"),
        ] {
            let other = at(fixtures::loaded(), kind, name);
            assert!(!changes(other, letter), "{letter} on {name}");
        }
        // The row that says how to connect AWS is no profile.
        assert!(!changes(fixtures::nothing_configured(), letter), "{letter}");
    }
    for row in fixtures::loaded().list.shown() {
        let model = at(fixtures::loaded(), row.id.kind, &row.id.name);
        let palette = press(model, KeyCode::Char('a')).model.palette.unwrap();
        assert_eq!(palette.input.as_str(), "connect ");
    }
}

#[test]
fn digits_and_tab_switch_tabs_without_an_effect() {
    let mut model = fixtures::loaded();
    for (key, tab) in [
        (KeyCode::Char('3'), Tab::Only(Kind::Api)),
        (KeyCode::Tab, Tab::Only(Kind::Db)),
        (KeyCode::BackTab, Tab::Only(Kind::Api)),
        (KeyCode::Char('0'), Tab::All),
    ] {
        let result = press(model, key);
        assert_eq!(result.model.list.tab, tab, "{key:?}");
        assert!(result.effects.is_empty(), "{key:?}: {:?}", result.effects);
        model = result.model;
    }
    // Typed into the search they stay in it.
    let model = press(model, KeyCode::Char('/')).model;
    let model = press(model, KeyCode::Char('2')).model;
    assert_eq!(model.list.tab, Tab::All);
    assert_eq!(model.list.search.as_str(), "2");
}

#[test]
fn the_search_is_typed_kept_edited_and_cleared() {
    for (query, found) in [("DEV", 1), ("zzz", 0)] {
        let all = fixtures::loaded().list.shown().len();
        let model = press(fixtures::loaded(), KeyCode::Char('/')).model;
        let model = type_text(model, query);
        assert!(model.list.searching && !model.should_exit);
        assert_eq!(model.list.shown().len(), found, "{query}");
        let kept = press(model, KeyCode::Enter).model;
        assert!(!kept.list.searching, "{query}");
        assert_eq!(kept.list.shown().len(), found, "{query}");
        assert!(press(kept.clone(), KeyCode::Char('/')).model.list.searching);
        let result = press(kept, KeyCode::Esc);
        assert_eq!(result.model.list.shown().len(), all, "{query}");
        assert!(!result.model.should_exit, "{query}");
        assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
    }
}

/// What was found is what a person goes on with; a search that is given up
/// leaves them where they were.
#[test]
fn enter_in_the_search_selects_the_row_it_found() {
    let at_dev = || at(fixtures::loaded(), Kind::Aws, "dev");
    let search = |text| type_text(press(at_dev(), KeyCode::Char('/')).model, text);
    let kept = press(search("sandbox"), KeyCode::Enter).model;
    assert_eq!(selected(&kept), "sandbox-mfa");
    let cleared = press(kept, KeyCode::Esc).model;
    assert_eq!(selected(&cleared), "sandbox-mfa");

    let given_up = press(search("sandbox"), KeyCode::Esc).model;
    assert_eq!(selected(&given_up), "dev");
    // Nothing was found, so nothing else is selected.
    let kept = press(search("zzz"), KeyCode::Enter).model;
    assert_eq!(selected(&press(kept, KeyCode::Esc).model), "dev");
    // A click keeps the search as Enter does.
    let all = TuiMessage::Clicked(crate::shell::tui::clicks::ClickTarget::Tab(0));
    let kept = tea_update(search("sandbox"), all).model;
    assert_eq!(selected(&press(kept, KeyCode::Esc).model), "sandbox-mfa");
}

/// The first row of a tab is only highlighted, until something is done to it.
#[test]
fn the_row_that_was_used_is_the_selected_one() {
    let model = at(fixtures::loaded(), Kind::Aws, "dev");
    let model = press(model, KeyCode::Char('3')).model;
    assert_eq!(selected(&model), "github");
    let back = press(model.clone(), KeyCode::Char('0')).model;
    assert_eq!(selected(&back), "dev");
    let used = press(model, KeyCode::Enter).model;
    assert_eq!(selected(&press(used, KeyCode::Char('0')).model), "github");

    let on_a_profile = || press(at(fixtures::loaded(), Kind::Db, "app"), KeyCode::Char('1')).model;
    for (letter, expected) in [
        ('o', "default"),
        ('s', "default"),
        ('r', "app"),
        ('x', "app"),
    ] {
        let after = press(on_a_profile(), KeyCode::Char(letter)).model;
        assert_eq!(selected(&after), "default", "{letter}");
        let back = press(after, KeyCode::Char('0')).model;
        assert_eq!(selected(&back), expected, "{letter}");
    }
}

#[test]
fn the_search_takes_q_and_edits_in_the_middle() {
    let model = press(fixtures::loaded(), KeyCode::Char('/')).model;
    let mut model = type_text(model, "AXQ");
    assert!(!model.should_exit);
    for key in [
        KeyCode::Backspace,
        KeyCode::Left,
        KeyCode::Delete,
        KeyCode::Char('p'),
        KeyCode::Char('p'),
    ] {
        model = press(model, key).model;
    }
    assert_eq!(model.list.search.as_str(), "App");
    assert_eq!(selected(&model), "app");
    // The arrows move among what is found meanwhile, and Esc ends both.
    let model = type_text(press(model, KeyCode::Esc).model, "/mfa");
    let model = press(model, KeyCode::Down).model;
    assert_eq!(selected(&model), "sandbox-mfa");
    let model = press(model, KeyCode::Esc).model;
    assert!(!model.list.searching);
    assert_eq!(selected(&model), "sandbox-mfa");
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let model = press(model, KeyCode::Char('/')).model;
    assert!(tea_update(model, TuiMessage::Key(ctrl_c)).model.should_exit);
}
