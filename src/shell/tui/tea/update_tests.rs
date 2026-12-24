//! Tests for the tea state transitions and their effects.

use super::*;
use crate::shell::tui::tea::effects::AssumeRoleEffect;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

fn key_event(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

fn rows(names: &[&str]) -> Vec<ProfileRow> {
    names
        .iter()
        .map(|name| ProfileRow {
            name: name.to_string(),
            kind: "aws",
            session: "-".into(),
            session_expires_at: None,
            active: false,
            auth: crate::domain::types::ProfileAuth::IamUser,
            region: None,
            mfa_serial: None,
            external_id: None,
            lack: None,
            needs_code: false,
        })
        .collect()
}

fn names(rows: &[ProfileRow]) -> Vec<&str> {
    rows.iter().map(|row| row.name.as_str()).collect()
}

fn key_event_with_mod(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

#[test]
fn test_initial_model() {
    let model = TuiModel::new(false, false);
    assert_eq!(model.screen, Screen::ProfileList);
    assert!(model.profiles.loading);
    assert!(!model.should_exit);
}

#[test]
fn test_quit_message() {
    let model = TuiModel::new(false, false);
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('q'))));
    assert!(result.model.should_exit);
    assert!(matches!(result.effects.first(), Some(TuiEffect::Exit)));
}

#[test]
fn test_ctrl_c_quits() {
    let model = TuiModel::new(false, false);
    let key = key_event_with_mod(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let result = tea_update(model, TuiMessage::Key(key));
    assert!(result.model.should_exit);
}

#[test]
fn test_profile_list_navigation() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = false;
    model.profiles.filtered_profiles = rows(&["profile1", "profile2", "profile3"]);

    // Move down
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Down)));
    assert_eq!(result.model.profiles.selected_index, 1);

    // Move up
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Up)));
    assert_eq!(result.model.profiles.selected_index, 0);

    // Move to end
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::End)));
    assert_eq!(result.model.profiles.selected_index, 2);
}

#[test]
fn test_toggle_readonly() {
    let model = TuiModel::new(false, false);
    assert!(!model.mode.readonly);

    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('r'))));
    assert!(result.model.mode.readonly);

    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Char('r'))));
    assert!(!result.model.mode.readonly);
}

#[test]
fn test_help_screen_toggle() {
    let model = TuiModel::new(false, false);

    // Enter help
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::F(1))));
    assert_eq!(result.model.screen, Screen::Help);

    // Exit help
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Esc)));
    assert_eq!(result.model.screen, Screen::ProfileList);
}

#[test]
fn test_mfa_input() {
    let mut model = TuiModel::new(false, false);
    model.screen = Screen::MfaInput;
    model.mfa_input = MfaInputModel {
        console_only: false,
        readonly: false,
        why: CodeAsked::NoSession,
        serial: "arn:aws:iam::123456789012:mfa/user".into(),
        profile: "test-profile".into(),
        value: String::new(),
    };

    // Enter digits
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('1'))));
    assert_eq!(result.model.mfa_input.value, "1");

    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Char('2'))));
    assert_eq!(result.model.mfa_input.value, "12");

    // Backspace
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Backspace)));
    assert_eq!(result.model.mfa_input.value, "1");

    // Cancel
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Esc)));
    assert_eq!(result.model.screen, Screen::ProfileList);
}

#[test]
fn mfa_input_debug_redacts_code() {
    let input = MfaInputModel {
        console_only: false,
        readonly: false,
        why: CodeAsked::NoSession,
        serial: "arn:aws:iam::123456789012:mfa/user".into(),
        profile: "test-profile".into(),
        value: "999999".into(),
    };
    let debug = format!("{input:?}");

    assert!(!debug.contains("999999"));
    assert!(debug.contains("value"));
}

#[test]
fn test_profiles_loaded_success() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = true;

    let result = tea_update(
        model,
        TuiMessage::ProfilesLoaded(ProfilesLoadedResult {
            profiles: Ok(rows(&["profile1", "profile2"])),
        }),
    );

    assert!(!result.model.profiles.loading);
    assert_eq!(result.model.profiles.all_profiles.len(), 2);
    assert_eq!(result.model.profiles.selected_index, 0);
    assert_eq!(result.model.selected_profile(), Some("profile1"));
}

#[test]
fn test_profiles_loaded_error() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = true;

    let result = tea_update(
        model,
        TuiMessage::ProfilesLoaded(ProfilesLoadedResult {
            profiles: Err("Network error".into()),
        }),
    );

    assert!(
        matches!(result.model.screen, Screen::Error(_)),
        "{:?}",
        result.model.screen
    );
}

#[test]
fn profile_search_types_q_and_preserves_control_c_to_quit() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = false;
    model.profiles.all_profiles = rows(&["dev", "qa"]);
    model.profiles.filtered_profiles = model.profiles.all_profiles.clone();
    let model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('/')))).model;
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('q'))));
    assert!(!result.model.should_exit);
    assert_eq!(result.model.search_query.as_str(), "q");
    assert_eq!(names(&result.model.profiles.filtered_profiles), ["qa"]);
    assert!(result.effects.is_empty());
    let result = tea_update(
        result.model,
        TuiMessage::Key(key_event_with_mod(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        )),
    );
    assert!(result.model.should_exit);
    assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));
}

#[test]
fn profile_search_accepts_shift_and_edits_in_the_middle() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = false;
    model.profiles.all_profiles = rows(&["dev", "production"]);
    model.profiles.filtered_profiles = model.profiles.all_profiles.clone();
    let mut model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('/')))).model;
    for ch in "PRXD".chars() {
        model = tea_update(
            model,
            TuiMessage::Key(key_event_with_mod(KeyCode::Char(ch), KeyModifiers::SHIFT)),
        )
        .model;
    }
    assert_eq!(model.search_query.as_str(), "PRXD");
    for code in [
        KeyCode::Left,
        KeyCode::Left,
        KeyCode::Delete,
        KeyCode::Char('O'),
    ] {
        model = tea_update(model, TuiMessage::Key(key_event(code))).model;
    }
    assert_eq!(model.search_query.as_str(), "PROD");
    assert_eq!(names(&model.profiles.filtered_profiles), ["production"]);
    let model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Left))).model;
    assert_eq!(names(&model.profiles.filtered_profiles), ["production"]);
}

#[test]
fn profile_search_filters_and_clears_profiles() {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = false;
    model.profiles.all_profiles = rows(&["dev", "production", "sandbox"]);
    model.profiles.filtered_profiles = model.profiles.all_profiles.clone();

    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('/'))));
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Char('p'))));

    assert_eq!(
        names(&result.model.profiles.filtered_profiles),
        ["production"]
    );

    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Backspace)));
    assert_eq!(
        names(&result.model.profiles.filtered_profiles),
        ["dev", "production", "sandbox"]
    );

    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Esc)));
    assert!(!result.model.searching);
}

#[test]
fn esc_clears_a_kept_filter_whether_or_not_it_matched() {
    for query in ["prod", "zzz"] {
        let mut model = TuiModel::new(false, false);
        model.profiles.loading = false;
        model.profiles.all_profiles = rows(&["dev", "production", "sandbox"]);
        model.profiles.filtered_profiles = model.profiles.all_profiles.clone();
        let mut model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char('/')))).model;
        for ch in query.chars() {
            model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char(ch)))).model;
        }
        let model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Enter))).model;
        assert!(!model.searching, "{query}");
        assert_eq!(model.search_query.as_str(), query);

        let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Esc)));
        assert!(result.model.search_query.is_empty(), "{query}");
        assert_eq!(
            names(&result.model.profiles.filtered_profiles),
            ["dev", "production", "sandbox"],
            "{query}"
        );
        assert!(!result.model.should_exit, "{query}");
        assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
    }
}

fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
    tea_update(model, TuiMessage::Key(key_event(code)))
}

fn load_rows(model: TuiModel, rows: Vec<ProfileRow>) -> TuiModel {
    tea_update(
        model,
        TuiMessage::ProfilesLoaded(ProfilesLoadedResult { profiles: Ok(rows) }),
    )
    .model
}

#[test]
fn reloaded_profiles_keep_the_search_and_the_selected_profile() {
    let mut model = press(
        load_rows(
            TuiModel::new(false, false),
            rows(&["dev", "ops-mfa", "sandbox-mfa"]),
        ),
        KeyCode::Char('/'),
    )
    .model;
    for ch in "mfa".chars() {
        model = press(model, KeyCode::Char(ch)).model;
    }
    let model = press(press(model, KeyCode::Enter).model, KeyCode::Down).model;
    assert_eq!(model.selected_profile(), Some("sandbox-mfa"));

    let mut fresh = rows(&["dev", "ops-mfa", "sandbox-mfa"]);
    fresh[2].session = "valid (11h 59m)".into();
    let model = load_rows(model, fresh);

    assert_eq!(model.search_query.as_str(), "mfa");
    assert_eq!(
        names(&model.profiles.filtered_profiles),
        ["ops-mfa", "sandbox-mfa"]
    );
    assert_eq!(
        model
            .selected_row()
            .map(|row| (row.name.as_str(), row.session.as_str())),
        Some(("sandbox-mfa", "valid (11h 59m)"))
    );
}

#[test]
fn leaving_the_success_screen_reads_the_rows_again() {
    use crate::shell::tui::testing::fixtures;
    // The assume may have cached an MFA session the list should show.
    let result = press(fixtures::success(), KeyCode::Esc);
    assert_eq!(result.model.screen, Screen::ProfileList);
    assert!(matches!(
        result.effects.as_slice(),
        [TuiEffect::LoadProfiles]
    ));
}

#[test]
fn incomplete_mfa_code_stays_on_the_prompt_until_the_sixth_digit() {
    let mut model = TuiModel::new(false, false);
    model.screen = Screen::MfaInput;
    model.mfa_input = MfaInputModel {
        console_only: false,
        readonly: false,
        why: CodeAsked::NoSession,
        serial: "arn:aws:iam::123456789012:mfa/user".into(),
        profile: "test-profile".into(),
        value: String::new(),
    };
    for digit in "12345".chars() {
        model = tea_update(model, TuiMessage::Key(key_event(KeyCode::Char(digit)))).model;
    }

    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Enter)));
    assert_eq!(result.model.screen, Screen::MfaInput);
    assert_eq!(result.model.mfa_input.value, "12345");
    assert!(result.effects.is_empty(), "{:?}", result.effects);

    let model = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Char('6')))).model;
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::Enter)));
    assert!(matches!(result.model.screen, Screen::Assuming(_)));
    assert!(matches!(
        result.effects.as_slice(),
        [TuiEffect::AssumeRole(AssumeRoleEffect { profile_name, mfa_token: Some(code), .. })]
            if profile_name == "test-profile" && code == "123456"
    ));
}

#[test]
fn a_tick_moves_the_clock_the_header_reads() {
    let now = crate::domain::types::Timestamp::from_timestamp(1_800_000_000, 0).unwrap();
    let result = tea_update(TuiModel::new(false, false), TuiMessage::Tick(now));
    assert_eq!(result.model.now, now);
    assert!(result.effects.is_empty(), "{:?}", result.effects);
}

mod tabs {
    use super::*;
    use crate::shell::tui::tea::sources::Tab;
    use crate::shell::tui::testing::fixtures;

    fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
        tea_update(model, TuiMessage::Key(key_event(code)))
    }

    #[test]
    fn a_screen_without_profiles_opens_on_the_first_tab_with_a_row() {
        let without_profiles = || {
            let mut model = fixtures::loaded();
            model.profiles.all_profiles.clear();
            model.profiles.filtered_profiles.clear();
            model
        };
        let mut only_db = fixtures::sources();
        only_db.auth.rows.clear();
        only_db.api.rows.clear();
        let loaded = |model, sources| tea_update(model, TuiMessage::SourcesLoaded(sources)).model;

        assert_eq!(loaded(without_profiles(), only_db.clone()).tab, Tab::Db);
        // Nothing anywhere: the AWS tab says how to begin.
        assert_eq!(loaded(without_profiles(), Default::default()).tab, Tab::Aws);
        // A profile to open on, and a tab a handoff came back to, both stay.
        assert_eq!(loaded(fixtures::loaded(), only_db.clone()).tab, Tab::Aws);
        let mut back = without_profiles();
        back.tab = Tab::S3;
        assert_eq!(loaded(back, only_db.clone()).tab, Tab::S3);
        // A failure to read the profiles stays on screen over its own tab.
        let mut failed = without_profiles();
        failed.screen = fixtures::error().screen;
        assert_eq!(loaded(failed, only_db).tab, Tab::Aws);
    }

    #[test]
    fn reloaded_sources_keep_each_tab_selected_row() {
        let model = fixtures::api_tab();
        let selected = model.sources.api.rows[model.sources.api.selected]
            .name
            .clone();
        // A reload builds every list with the first row selected, and a row
        // added to the configuration meanwhile moves the others down.
        let mut fresh = model.sources.clone();
        let mut added = fresh.api.rows[0].clone();
        added.name = "added".into();
        fresh.api.rows.insert(0, added);
        fresh.api.selected = 0;

        let model = tea_update(model, TuiMessage::SourcesLoaded(fresh)).model;

        let api = &model.sources.api;
        assert_eq!(api.rows[api.selected].name, selected);
    }

    #[test]
    fn digits_and_tab_switch_tabs_without_an_effect() {
        let mut model = fixtures::loaded();
        model.sources = fixtures::sources();
        for (code, tab) in [
            (KeyCode::Char('3'), Tab::Api),
            (KeyCode::Tab, Tab::Db),
            (KeyCode::Tab, Tab::Data),
            (KeyCode::Tab, Tab::S3),
            (KeyCode::Tab, Tab::Aws),
            (KeyCode::BackTab, Tab::S3),
            (KeyCode::Char('6'), Tab::S3),
            (KeyCode::Char('2'), Tab::Auth),
            (KeyCode::Char('1'), Tab::Aws),
        ] {
            let result = press(model, code);
            assert_eq!(result.model.tab, tab, "{code:?}");
            assert!(result.effects.is_empty(), "{code:?}: {:?}", result.effects);
            model = result.model;
        }
        // The AWS tab keeps its keys and its selection.
        let result = press(model, KeyCode::Down);
        assert_eq!(result.model.profiles.selected_index, 1);
    }

    #[test]
    fn a_digit_typed_into_the_search_stays_in_the_search() {
        let model = press(fixtures::loaded(), KeyCode::Char('/')).model;
        let result = press(model, KeyCode::Char('2'));
        assert_eq!(result.model.tab, Tab::Aws);
        assert_eq!(result.model.search_query.as_str(), "2");
    }

    #[test]
    fn a_source_tab_moves_its_own_selection_and_leaves_aws_alone() {
        let mut model = fixtures::loaded();
        model.sources = fixtures::sources();
        let model = press(model, KeyCode::Char('2')).model;
        let model = press(model, KeyCode::Down).model;
        assert_eq!(model.sources.auth.selected, 1);
        assert_eq!(model.profiles.selected_index, 0);
        // `/`, `r` and `c` belong to the AWS tab.
        let model = press(model, KeyCode::Char('/')).model;
        assert!(!model.searching);
        let model = press(model, KeyCode::Char('r')).model;
        assert!(!model.mode.readonly);
    }

    #[test]
    fn enter_on_an_api_with_a_description_hands_off_to_the_explorer() {
        let mut model = fixtures::loaded();
        model.sources = fixtures::sources();
        let model = press(model, KeyCode::Char('3')).model;
        let result = press(model, KeyCode::Enter);
        assert_eq!(
            result.model.handoff,
            Some(Handoff::Run(vec!["api".to_string(), "github".to_string()]))
        );
        assert!(result.model.should_exit);
        assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));
    }

    #[test]
    fn enter_on_an_api_without_a_description_says_why_and_stays() {
        let mut model = fixtures::loaded();
        model.sources = fixtures::sources();
        model.tab = Tab::Api;
        model.sources.api.selected = 1;
        let result = press(model, KeyCode::Enter);
        assert_eq!(result.model.handoff, None);
        assert!(!result.model.should_exit);
        let explained = Screen::Explanation(
            "Call it: kurama api internal /<path> (it has no description to explore)".into(),
        );
        assert_eq!(result.model.screen, explained);
        // It stays until it is closed.
        let model = press(result.model, KeyCode::Up).model;
        assert_eq!(model.screen, explained);
        for key in [KeyCode::Enter, KeyCode::Esc, KeyCode::Char('q')] {
            let closed = press(model.clone(), key).model;
            assert_eq!(closed.screen, Screen::ProfileList);
            assert!(!closed.should_exit, "{key}");
        }
    }
}

mod palette {
    use super::*;
    use crate::domain::types::request_history::HistoryEntry;
    use crate::shell::tui::tea::effects::AssumeRoleEffect;
    use crate::shell::tui::tea::messages::{AssumeRoleError, AssumeRoleResult};
    use crate::shell::tui::tea::palette::PaletteFiles;
    use crate::shell::tui::tea::palette_items::{PaletteTarget, Place};
    use crate::shell::tui::tea::sources::{Tab, update_source_key};
    use crate::shell::tui::testing::fixtures;

    fn press_with(model: TuiModel, code: KeyCode, modifiers: KeyModifiers) -> UpdateResult {
        tea_update(model, TuiMessage::Key(KeyEvent::new(code, modifiers)))
    }

    fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
        press_with(model, code, KeyModifiers::NONE)
    }

    fn with_sources() -> TuiModel {
        let mut model = fixtures::loaded();
        model.sources = fixtures::sources();
        model.palette_files = Some(PaletteFiles {
            items: vec![fixtures::operation("pets", "pets/get", "GET /pets/{petId}")],
            used: Vec::new(),
        });
        model
    }

    /// Open the palette, type `query` and press Enter.
    fn choose(model: TuiModel, query: &str) -> UpdateResult {
        let mut model = press_with(model, KeyCode::Char('k'), KeyModifiers::CONTROL).model;
        for c in query.chars() {
            model = press(model, KeyCode::Char(c)).model;
        }
        press(model, KeyCode::Enter)
    }

    #[test]
    fn ctrl_k_or_colon_opens_it_and_reads_the_files_once() {
        let mut model = with_sources();
        let files = model.palette_files.take().unwrap();
        let result = press_with(model, KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert!(matches!(
            result.effects.as_slice(),
            [TuiEffect::ReadPaletteFiles]
        ));
        let model = tea_update(result.model, TuiMessage::PaletteFilesRead(files)).model;
        let palette = model.palette.as_ref().unwrap();
        assert!(
            palette
                .matches
                .iter()
                .any(|index| palette.items[*index].name == "pets/get"),
            "the operations join the open palette"
        );
        let model = press(model, KeyCode::Esc).model;
        assert!(model.palette.is_none());
        let result = press(model, KeyCode::Char(':'));
        assert!(result.model.palette.is_some());
        assert!(result.effects.is_empty(), "read once: {:?}", result.effects);
        // q is typed into the query, not a quit.
        let result = press(result.model, KeyCode::Char('q'));
        assert!(!result.model.should_exit);
        assert_eq!(result.model.palette.unwrap().input.as_str(), "q");
    }

    #[test]
    fn an_operation_hands_off_to_its_form_and_a_profile_is_selected() {
        let result = choose(with_sources(), "pets/get");
        assert_eq!(
            result.model.handoff,
            Some(Handoff::Explore {
                api: "pets".into(),
                entry: HistoryEntry {
                    operation: "pets/get".into(),
                    params: Vec::new(),
                    name: None,
                },
            })
        );
        assert!(result.model.should_exit);
        assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));

        let model = choose(with_sources(), "sandbox").model;
        assert!(model.palette.is_none());
        assert!(!model.should_exit);
        assert_eq!(model.tab, Tab::Aws);
        assert_eq!(model.selected_profile(), Some("sandbox-mfa"));
        let model = choose(with_sources(), "github").model;
        assert_eq!(model.tab, Tab::Auth);
        assert_eq!(model.handoff, None, "an auth row is shown, not run");
    }

    /// Whatever the palette starts is refused where its key is.
    #[test]
    fn nothing_starts_from_it_while_a_console_opens() {
        for query in [
            "pets/get",
            "assume dev",
            "console dev",
            "s3 dev",
            "open app",
        ] {
            let mut opening = with_sources();
            opening.opening = fixtures::opening_console().opening;
            let result = choose(opening, query);
            assert_eq!(result.model.handoff, None, "{query}");
            assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
            let notice = result.model.notice.unwrap();
            assert!(notice.starts_with("Esc first"), "{query}: {notice}");
        }
        // Nor before a console that did not open has said so.
        let mut failed =
            press_with(with_sources(), KeyCode::Char('k'), KeyModifiers::CONTROL).model;
        for c in "pets/get".chars() {
            failed = press(failed, KeyCode::Char(c)).model;
        }
        failed.next_screen = Some(Screen::MfaInput);
        let result = press(failed, KeyCode::Enter);
        assert_eq!(result.model.handoff, None);
        assert_eq!(result.model.screen, Screen::MfaInput);
    }

    /// What a key can change on the home screen.
    fn state(model: &TuiModel) -> String {
        format!(
            "{:?} {:?} {:?} {:?} {} {} {} {:?} {:?} {:?} {}",
            model.tab,
            model.screen,
            model.selected_profile(),
            model
                .sources
                .list(model.tab)
                .map(|list| (list.selected, list.rows.len())),
            model.searching,
            model.mode.readonly,
            model.mode.console_launch,
            model.handoff,
            model.notice,
            model.used,
            model.should_exit,
        )
    }

    /// Every action a key of a tab starts can be typed instead, and does what
    /// the key does on that row.
    #[test]
    fn an_action_does_what_its_key_does() {
        let row = |tab, name: &str| Place::Row {
            tab,
            name: name.into(),
        };
        let dev = || Place::Profile("dev".into());
        for (query, at, key) in [
            ("assume dev", dev(), KeyCode::Enter),
            ("dev console", dev(), KeyCode::Char('o')),
            ("s3 dev", dev(), KeyCode::Char('s')),
            ("login github", row(Tab::Auth, "github"), KeyCode::Enter),
            ("explore github", row(Tab::Api, "github"), KeyCode::Enter),
            ("open app", row(Tab::Db, "app"), KeyCode::Enter),
            ("readonly mode", Place::Tab(Tab::Aws), KeyCode::Char('r')),
            ("auto-open", Place::Tab(Tab::Aws), KeyCode::Char('c')),
            ("search profiles", Place::Tab(Tab::Aws), KeyCode::Char('/')),
            ("help", Place::Tab(Tab::Auth), KeyCode::Char('?')),
            ("quit", Place::Tab(Tab::Auth), KeyCode::Char('q')),
            ("tab api", Place::Tab(Tab::Auth), KeyCode::Char('3')),
        ] {
            // From another tab, so that the place matters.
            let mut start = with_sources();
            start.tab = Tab::Auth;
            let chosen = choose(start.clone(), query);
            match &at {
                Place::Tab(tab) => start.tab = *tab,
                Place::Profile(name) => {
                    start.tab = Tab::Aws;
                    start.profiles.selected_index = start
                        .profiles
                        .filtered_profiles
                        .iter()
                        .position(|row| row.name == *name)
                        .unwrap();
                }
                Place::Row { tab, name } => {
                    start.tab = *tab;
                    let list = start.sources.list_mut(*tab).unwrap();
                    list.selected = list.rows.iter().position(|row| row.name == *name).unwrap();
                }
            }
            let pressed = press(start, key);
            assert_eq!(state(&chosen.model), state(&pressed.model), "{query}");
            assert_eq!(
                format!("{:?}", chosen.effects),
                format!("{:?}", pressed.effects),
                "{query}"
            );
        }
    }

    /// An action without a name is the selected row's.
    #[test]
    fn an_action_alone_is_for_the_selected_row() {
        let mut model = with_sources();
        model.profiles.selected_index = 2;
        let selected = model.selected_profile().unwrap().to_owned();
        let result = choose(model.clone(), "console");
        assert_eq!(result.model.opening.unwrap().profile, selected);
        // A row that cannot do it says so; another one is not used instead.
        model.profiles.selected_index = 0;
        assert_eq!(model.selected_profile(), Some("default"));
        model.profiles.all_profiles[0].auth = Default::default();
        model.profiles.filtered_profiles[0].auth = Default::default();
        for query in ["console", "console default"] {
            let result = choose(model.clone(), query);
            assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
            assert_eq!(result.model.selected_profile(), Some("default"));
            assert!(result.model.notice.unwrap().contains("role_arn"));
        }
        // From another tab, the one selected on the tab that has the action.
        let auth = &mut model.sources.auth;
        auth.selected = auth
            .rows
            .iter()
            .position(|row| row.name == "openai")
            .unwrap();
        for query in ["login", "logi"] {
            let result = choose(model.clone(), query);
            assert_eq!(result.model.handoff, None);
            let Screen::Explanation(why) = result.model.screen else {
                panic!("{:?}", result.model.screen);
            };
            assert!(why.starts_with("openai"), "{why}");
        }
    }

    /// A bare name goes to its row: a row that another tab has selected runs
    /// nothing for it.
    #[test]
    fn a_name_alone_selects_and_runs_nothing() {
        let mut model = with_sources();
        model.sources.db.rows[0].name = "dev".into();
        model.sources.db.selected = 0;
        let result = choose(model, "dev");
        assert!(result.effects.is_empty(), "{:?}", result.effects);
        assert_eq!(result.model.handoff, None);
        assert_eq!(result.model.selected_profile(), Some("dev"));
    }

    /// The rows are read again while the palette is open: what it offered of a
    /// row that is gone is done to no other.
    #[test]
    fn an_action_on_a_row_that_is_gone_does_nothing() {
        for (query, gone) in [
            ("console dev", "dev"),
            ("readonly dev", "dev"),
            ("open app", "app"),
        ] {
            let mut model =
                press_with(with_sources(), KeyCode::Char('k'), KeyModifiers::CONTROL).model;
            for c in query.chars() {
                model = press(model, KeyCode::Char(c)).model;
            }
            model.profiles.all_profiles.retain(|row| row.name != gone);
            model.sources.db.rows.retain(|row| row.name != gone);
            let before = state(&model);
            let result = press(model, KeyCode::Enter);
            assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
            let notice = result.model.notice.clone().unwrap();
            assert!(notice.starts_with(gone), "{notice}");
            let after = TuiModel {
                notice: None,
                ..result.model
            };
            assert_eq!(state(&after), before, "{query}");
        }
    }

    /// While the mode is on, Enter alone asks for readonly credentials.
    #[test]
    fn the_keys_shown_for_readonly_follow_the_mode() {
        for (mode, keys) in [(false, "r Enter"), (true, "Enter")] {
            let mut model = with_sources();
            model.mode.readonly = mode;
            let model = press_with(model, KeyCode::Char('k'), KeyModifiers::CONTROL).model;
            let items = model.palette.unwrap().items;
            let item = items.iter().find(|item| item.name == "readonly dev");
            assert_eq!(item.unwrap().key, keys);
        }
    }

    /// Readonly credentials without the mode: the mode is as it was, and what
    /// comes after the answer knows what was asked for.
    #[test]
    fn readonly_applies_to_the_one_action() {
        let result = choose(with_sources(), "readonly dev");
        assert!(matches!(
            result.effects.as_slice(),
            [TuiEffect::AssumeRole(AssumeRoleEffect { profile_name, readonly: true, .. })]
                if profile_name == "dev"
        ));
        assert!(!result.model.mode.readonly);
        assert!(matches!(&result.model.screen, Screen::Assuming(assuming) if assuming.readonly));
        let mfa = AssumeRoleResult {
            profile_name: "dev".into(),
            result: Err(AssumeRoleError::MfaRequired {
                serial: "arn:aws:iam::123456789012:mfa/agent".into(),
                why: CodeAsked::NoSession,
            }),
        };
        let model = tea_update(result.model, TuiMessage::AssumeRoleCompleted(mfa)).model;
        assert!(model.mfa_input.readonly);
    }

    /// Without a query, what was started last is first, then what an earlier
    /// run used.
    #[test]
    fn an_empty_query_offers_what_was_used_last() {
        let mut model = with_sources();
        model.palette_files.as_mut().unwrap().used = vec![
            PaletteTarget::Show(Place::Row {
                tab: Tab::Db,
                name: "app".into(),
            }),
            PaletteTarget::Show(Place::Profile("gone".into())),
        ];
        model.tab = Tab::Auth;
        let mut model = update_source_key(model, KeyEvent::from(KeyCode::Enter)).model;
        assert!(model.handoff.take().is_some());
        model.should_exit = false;
        let started = model.sources.auth.rows[0].name.clone();
        let model = press_with(model, KeyCode::Char('k'), KeyModifiers::CONTROL).model;
        let palette = model.palette.as_ref().unwrap();
        let names: Vec<&str> = palette
            .matches
            .iter()
            .take(3)
            .map(|index| palette.items[*index].name.as_str())
            .collect();
        assert_eq!(names[..2], [&format!("login {started}"), "open app"]);
        assert_eq!(names[2], started, "then the selected row, before the rest");
        assert_eq!(
            palette.recent.len(),
            2,
            "a profile that is gone is not offered"
        );
    }
}
