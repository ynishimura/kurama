//! Tests for the tea state transitions and their effects.

use super::*;
use crate::shell::tui::tea::effects::AssumeRoleEffect;
use crate::shell::tui::tea::rows::Kind;
use crate::shell::tui::testing::fixtures;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

fn key_event(code: KeyCode) -> KeyEvent {
    KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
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
    assert_eq!(model.screen, Screen::Home);
    assert!(model.list.loading);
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
fn test_toggle_readonly() {
    let model = fixtures::loaded();
    assert!(!model.mode.readonly);
    let model = press(model, KeyCode::Char('r')).model;
    assert!(model.mode.readonly);
    let model = press(model, KeyCode::Char('r')).model;
    assert!(!model.mode.readonly);
}

#[test]
fn test_help_screen_toggle() {
    let model = TuiModel::new(false, false);

    // Enter help
    let result = tea_update(model, TuiMessage::Key(key_event(KeyCode::F(1))));
    assert_eq!(result.model.screen, Screen::Help);

    // Exit help
    let result = tea_update(result.model, TuiMessage::Key(key_event(KeyCode::Esc)));
    assert_eq!(result.model.screen, Screen::Home);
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
    assert_eq!(result.model.screen, Screen::Home);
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

/// The rows that could be read are there behind the reason why no profile is.
#[test]
fn profiles_that_cannot_be_read_are_a_failure_over_the_rest() {
    let loaded = LoadedRows {
        rows: fixtures::nothing_configured().list.rows,
        profiles_failed: Some("~/.aws/config: line 3".into()),
        ..LoadedRows::default()
    };
    let model = TuiModel::new(false, false);
    let model = tea_update(model, TuiMessage::RowsLoaded(loaded)).model;
    let Screen::Error(error) = &model.screen else {
        panic!("{:?}", model.screen);
    };
    assert_eq!(error.message, "~/.aws/config: line 3");
    assert!(!model.list.loading);
    let closed = press(model, KeyCode::Enter);
    assert_eq!(closed.model.screen, Screen::Home);
    assert!(!closed.model.list.shown().is_empty());

    // The rows are read again, and the same failure is not said again.
    assert!(matches!(closed.effects.as_slice(), [TuiEffect::LoadRows]));
    let loaded = |why: Option<&str>| {
        TuiMessage::RowsLoaded(LoadedRows {
            profiles_failed: why.map(str::to_owned),
            ..LoadedRows::default()
        })
    };
    let model = tea_update(closed.model, loaded(Some("~/.aws/config: line 3"))).model;
    assert_eq!(model.screen, Screen::Home);
    let model = tea_update(model, loaded(None)).model;
    let model = tea_update(model, loaded(Some("~/.aws/config: line 3"))).model;
    assert!(matches!(model.screen, Screen::Error(_)));
}

fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
    tea_update(model, TuiMessage::Key(key_event(code)))
}

#[test]
fn rows_read_again_keep_the_tab_the_search_and_the_selected_row() {
    let mut model = press(fixtures::loaded(), KeyCode::Char('1')).model;
    for key in "/mfa".chars().map(KeyCode::Char) {
        model = press(model, key).model;
    }
    let model = press(press(model, KeyCode::Enter).model, KeyCode::Down).model;
    let selected = |model: &TuiModel| {
        let row = model.list.selected_row().unwrap();
        (row.id.name.clone(), row.state.clone())
    };
    assert_eq!(
        selected(&model),
        ("sandbox-mfa".into(), "needs an MFA code".into())
    );

    let mut rows = model.list.rows.clone();
    rows.insert(0, fixtures::profile_row("added-mfa"));
    let row = rows.iter_mut().find(|row| row.id.name == "sandbox-mfa");
    row.unwrap().state = "ready (11h 59m)".into();
    let loaded = LoadedRows {
        rows,
        ..LoadedRows::default()
    };
    let model = tea_update(model, TuiMessage::RowsLoaded(loaded)).model;

    let expected = ("sandbox-mfa".into(), "ready (11h 59m)".into());
    assert_eq!(selected(&model), expected);
    assert_eq!(model.list.tab, Tab::Only(Kind::Aws));
    assert_eq!(model.list.search.as_str(), "mfa");
    assert_eq!(model.list.shown().len(), 3);
}

#[test]
fn leaving_a_result_reads_the_rows_again() {
    // The assume may have cached an MFA session the list should show, and what
    // an error or a note asks for may be done in another terminal by now.
    let over = |screen| TuiModel {
        screen,
        ..fixtures::loaded()
    };
    let error = Screen::Error(ErrorModel {
        message: "no access keys".into(),
        console_fallback: None,
    });
    for model in [
        fixtures::success(),
        over(error),
        over(Screen::Explanation("run `aws configure`".into())),
    ] {
        let result = press(model, KeyCode::Esc);
        assert_eq!(result.model.screen, Screen::Home);
        assert!(matches!(result.effects.as_slice(), [TuiEffect::LoadRows]));
    }
    assert!(press(over(Screen::Help), KeyCode::Esc).effects.is_empty());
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

mod palette {
    use super::*;
    use crate::domain::types::request_history::HistoryEntry;
    use crate::shell::tui::tea::messages::{AssumeRoleError, AssumeRoleResult};
    use crate::shell::tui::tea::palette::PaletteFiles;
    use crate::shell::tui::tea::palette_items::PaletteTarget;
    use crate::shell::tui::tea::rows::RowId;
    use crate::shell::tui::testing::fixtures::at;

    fn press_with(model: TuiModel, code: KeyCode, modifiers: KeyModifiers) -> UpdateResult {
        tea_update(model, TuiMessage::Key(KeyEvent::new(code, modifiers)))
    }

    fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
        press_with(model, code, KeyModifiers::NONE)
    }

    fn with_files() -> TuiModel {
        let mut model = fixtures::loaded();
        model.palette_files = Some(PaletteFiles {
            items: vec![fixtures::operation(
                "github",
                "pets/get",
                "GET /pets/{petId}",
            )],
            used: Vec::new(),
        });
        model
    }

    fn selected(model: &TuiModel) -> RowId {
        model.list.selected_row().unwrap().id.clone()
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
        let mut model = with_files();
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
        let result = choose(with_files(), "pets/get");
        assert_eq!(
            result.model.handoff,
            Some(Handoff::Explore {
                api: "github".into(),
                entry: HistoryEntry {
                    operation: "pets/get".into(),
                    params: Vec::new(),
                    name: None,
                },
            })
        );
        assert!(result.model.should_exit);
        assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));

        let model = choose(with_files(), "sandbox").model;
        assert!(model.palette.is_none());
        assert!(!model.should_exit);
        assert_eq!(selected(&model), RowId::new(Kind::Aws, "sandbox-mfa"));
        assert_eq!(model.list.tab, Tab::All);
        // The login of an API is on the tab of the sources alone.
        let model = choose(with_files(), "github").model;
        assert_eq!(selected(&model), RowId::new(Kind::Auth, "github"));
        assert_eq!(model.list.tab, Tab::Only(Kind::Auth));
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
            "connect aws",
            "connect github",
        ] {
            let mut opening = with_files();
            opening.opening = fixtures::opening_console().opening;
            let result = choose(opening, query);
            assert_eq!(result.model.handoff, None, "{query}");
            assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
            let notice = result.model.notice.unwrap();
            assert!(notice.starts_with("Esc first"), "{query}: {notice}");
        }
        // Nor before a console that did not open has said so.
        let mut failed = press_with(with_files(), KeyCode::Char('k'), KeyModifiers::CONTROL).model;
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
            "{:?} {:?} {:?} {} {} {} {:?} {:?} {:?} {}",
            model.list.tab,
            model.screen,
            selected(model),
            model.list.searching,
            model.mode.readonly,
            model.mode.console_launch,
            model.handoff,
            model.notice,
            model.used,
            model.should_exit,
        )
    }

    /// Every action a key starts can be typed instead, and does what
    /// the key does on that row.
    #[test]
    fn an_action_does_what_its_key_does() {
        let row = |kind, name| Some((kind, name));
        let dev = row(Kind::Aws, "dev");
        for (query, on, key) in [
            ("assume dev", dev, KeyCode::Enter),
            ("dev console", dev, KeyCode::Char('o')),
            ("s3 dev", dev, KeyCode::Char('s')),
            ("login github", row(Kind::Auth, "github"), KeyCode::Enter),
            ("explore github", row(Kind::Api, "github"), KeyCode::Enter),
            ("explore notes", row(Kind::Api, "notes"), KeyCode::Enter),
            ("open app", row(Kind::Db, "app"), KeyCode::Enter),
            ("search", None, KeyCode::Char('/')),
            ("help", None, KeyCode::Char('?')),
            ("quit", None, KeyCode::Char('q')),
            ("tab api", None, KeyCode::Char('3')),
            ("tab all", None, KeyCode::Char('0')),
        ] {
            // From another row, so that the place matters.
            let start = at(with_files(), Kind::S3, "assets");
            let chosen = choose(start.clone(), query);
            let there = match on {
                Some((kind, name)) => at(start, kind, name),
                None => start,
            };
            let pressed = press(there, key);
            assert_eq!(state(&chosen.model), state(&pressed.model), "{query}");
            assert_eq!(
                format!("{:?}", chosen.effects),
                format!("{:?}", pressed.effects),
                "{query}"
            );
        }
    }

    /// No row is needed for a mode, so none is selected for it: the next
    /// Enter is for the one the person is on.
    #[test]
    fn a_mode_is_switched_where_the_person_is() {
        let mut start = at(with_files(), Kind::S3, "assets");
        start.list.tab = Tab::Only(Kind::S3);
        start.list.search = "ass".into();
        let place = |model: &TuiModel| {
            let list = &model.list;
            (list.tab, list.search.as_str().to_owned(), selected(model))
        };
        for (query, mode) in [
            (
                "readonly mode",
                AppMode {
                    readonly: true,
                    console_launch: false,
                },
            ),
            (
                "auto-open",
                AppMode {
                    readonly: false,
                    console_launch: true,
                },
            ),
        ] {
            let on = choose(start.clone(), query).model;
            assert_eq!((&on.mode, place(&on)), (&mode, place(&start)), "{query}");
            let off = choose(on, query).model;
            assert_eq!((&off.mode, place(&off)), (&start.mode, place(&start)));
        }
    }

    /// An action without a name is the selected row's.
    #[test]
    fn an_action_alone_is_for_the_selected_row() {
        let model = at(with_files(), Kind::Aws, "ops-mfa");
        let result = choose(model, "console");
        assert_eq!(result.model.opening.unwrap().profile, "ops-mfa");
        // A row that cannot do it says so; another one is not used instead.
        for query in ["console", "console default"] {
            let result = choose(fixtures::iam_user(), query);
            assert!(result.effects.is_empty(), "{query}: {:?}", result.effects);
            assert_eq!(selected(&result.model), RowId::new(Kind::Aws, "default"));
            assert!(result.model.notice.unwrap().contains("role_arn"));
        }
        for query in ["login", "logi"] {
            let model = at(with_files(), Kind::Auth, "deploy");
            let result = choose(model, query);
            assert_eq!(result.model.handoff, None);
            let Screen::Explanation(why) = result.model.screen else {
                panic!("{:?}", result.model.screen);
            };
            assert!(why.starts_with("deploy"), "{why}");
        }
    }

    /// A bare name goes to its row: another selected one of that name runs
    /// nothing for it.
    #[test]
    fn a_name_alone_selects_and_runs_nothing() {
        let mut model = with_files();
        let row = model.list.rows.iter_mut().find(|row| row.id.name == "app");
        row.unwrap().id.name = "dev".into();
        let result = choose(at(model, Kind::Db, "dev"), "dev");
        assert!(result.effects.is_empty(), "{:?}", result.effects);
        assert_eq!(result.model.handoff, None);
        assert_eq!(result.model.list.selected_row().unwrap().id.name, "dev");
    }

    /// What is not there yet is offered as `connect`, once; the modes only
    /// where a profile has a use for them.
    #[test]
    fn what_can_be_connected_is_offered_as_an_action_alone() {
        let items = model_items(&fixtures::nothing_configured());
        let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
        let github = names.iter().filter(|name| name.ends_with("github"));
        assert_eq!(github.collect::<Vec<_>>(), [&"connect github"]);
        let aws = names.iter().filter(|name| name.ends_with("aws"));
        assert_eq!(aws.collect::<Vec<_>>(), [&"connect aws"]);
        assert!(!names.contains(&"readonly mode"), "{names:?}");
        assert!(names.contains(&"tab All"), "{names:?}");
    }

    /// `connect` alone is for the selected row too, and does what Enter does.
    #[test]
    fn a_row_to_connect_is_found_by_its_verb_and_its_name() {
        let on = |name| {
            let kind = if name == "aws" { Kind::Aws } else { Kind::Api };
            at(fixtures::nothing_configured(), kind, name)
        };
        for (query, from, name) in [
            ("connect", "linear", "linear"),
            ("connect", "aws", "aws"),
            ("connect linear", "aws", "linear"),
            ("aws", "linear", "aws"),
            ("linear", "aws", "linear"),
        ] {
            let mut chosen = choose(on(from), query).model;
            match &mut chosen.screen {
                Screen::AddProvider(dialog) => dialog.chosen_in = None,
                Screen::ConnectAws(dialog) => dialog.chosen_in = None,
                other => panic!("{other:?}"),
            }
            let entered = press(on(name), KeyCode::Enter).model;
            assert_eq!(chosen.screen, entered.screen, "{query} from {from}");
        }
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
                press_with(with_files(), KeyCode::Char('k'), KeyModifiers::CONTROL).model;
            for c in query.chars() {
                model = press(model, KeyCode::Char(c)).model;
            }
            model.list.rows.retain(|row| row.id.name != gone);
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
            let mut model = with_files();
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
        let result = choose(with_files(), "readonly dev");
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
        let mut model = with_files();
        model.palette_files.as_mut().unwrap().used = vec![
            PaletteTarget::Show(RowId::new(Kind::Db, "app")),
            PaletteTarget::Show(RowId::new(Kind::Aws, "gone")),
        ];
        let started = "notes";
        let model = at(model, Kind::Auth, started);
        let mut model = press(model, KeyCode::Enter).model;
        assert!(model.handoff.take().is_some());
        model.should_exit = false;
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
