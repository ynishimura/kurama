//! Tests of what the home screen asks AWS for, and of every answer.

use super::*;
use crate::shell::tui::tea::messages::{CodeAsked, TuiMessage};
use crate::shell::tui::tea::rows::Kind;
use crate::shell::tui::tea::update::tea_update;
use crate::shell::tui::testing::fixtures::{self, at};
use crate::shell::tui::testing::{buffer_text, render_buffer};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
    tea_update(
        model,
        TuiMessage::Key(KeyEvent::new(code, KeyModifiers::NONE)),
    )
}

/// The list with `dev` selected.
fn on_dev() -> TuiModel {
    at(fixtures::loaded(), Kind::Aws, "dev")
}

fn selected(model: &TuiModel) -> &str {
    &model.list.selected_row().unwrap().id.name
}

/// `dev` selected and auto-open on, its role asked for with Enter.
fn auto_open() -> TuiModel {
    let model = press(on_dev(), KeyCode::Char('c')).model;
    press(model, KeyCode::Enter).model
}

fn assumed(profile: &str) -> TuiMessage {
    TuiMessage::AssumeRoleCompleted(AssumeRoleResult {
        profile_name: profile.into(),
        result: Ok(CredentialsInfo {
            credentials: crate::domain::Credentials::new(
                "ASIA123".into(),
                "secret".into(),
                Some("token".into()),
                None,
            ),
            region: None,
        }),
    })
}

fn needs_mfa(profile: &str) -> TuiMessage {
    TuiMessage::AssumeRoleCompleted(AssumeRoleResult {
        profile_name: profile.into(),
        result: Err(AssumeRoleError::MfaRequired {
            serial: "device".into(),
            why: CodeAsked::NoSession,
        }),
    })
}

fn url(result: Result<&str, &str>) -> TuiMessage {
    TuiMessage::ConsoleUrlGenerated(ConsoleUrlResult {
        result: result.map(str::to_owned).map_err(str::to_owned),
    })
}

fn browser(result: Result<(), &str>) -> TuiMessage {
    TuiMessage::BrowserOpened(BrowserOpenResult {
        result: result.map_err(str::to_owned),
    })
}

fn console_url_effects(effects: &[TuiEffect]) -> Vec<(String, String, Option<String>)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            TuiEffect::GenerateConsoleUrl(effect) => Some((
                effect.credentials.access_key_id.clone(),
                effect.credentials.secret_access_key.clone(),
                effect.credentials.session_token.clone(),
            )),
            _ => None,
        })
        .collect()
}

/// The profiles whose credentials the effects hand to the shell.
fn exported(effects: &[TuiEffect]) -> Vec<&str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            TuiEffect::WriteCredentials(write) => Some(write.profile_name.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_role_that_needs_mfa_asks_for_the_code_of_its_profile() {
    let started = press(on_dev(), KeyCode::Enter);
    let result = tea_update(started.model, needs_mfa("dev"));
    assert_eq!(result.model.screen, Screen::MfaInput);
    assert_eq!(result.model.mfa_input.profile, "dev");
    assert!(!result.model.mfa_input.console_only);
}

/// What was asked for goes along, so that the sign-in leads to it.
#[test]
fn a_role_that_needs_a_sign_in_leaves_for_it_with_what_was_asked_for() {
    for (key, console_only) in [(KeyCode::Enter, false), (KeyCode::Char('o'), true)] {
        let asked = press(press(on_dev(), KeyCode::Char('r')).model, key).model;
        let answer = TuiMessage::AssumeRoleCompleted(AssumeRoleResult {
            profile_name: "dev".into(),
            result: Err(AssumeRoleError::SignInNeeded {
                source: "corp".into(),
            }),
        });
        let left = tea_update(asked, answer);

        assert!(matches!(left.effects[..], [TuiEffect::Exit]), "{key:?}");
        assert_eq!(left.model.screen, Screen::Home);
        assert!(left.model.opening.is_none());
        let then = RoleRequest {
            profile: "dev".into(),
            console_only,
            readonly: true,
        };
        let source = "corp".into();
        assert_eq!(left.model.handoff, Some(Handoff::SignIn { source, then }));
    }
}

#[test]
fn a_role_for_the_shell_is_exported_once_it_is_assumed() {
    let started = press(on_dev(), KeyCode::Enter);
    assert!(matches!(&started.model.screen, Screen::Assuming(assuming)
        if assuming.profile == "dev" && assuming.started == started.model.now));
    let result = tea_update(started.model, assumed("dev"));
    assert_eq!(exported(&result.effects), ["dev"]);
    assert!(console_url_effects(&result.effects).is_empty());
    assert!(matches!(&result.model.screen, Screen::Success(success)
        if success.profile == "dev" && success.access_key_id == "ASIA123"));
}

#[test]
fn esc_stops_a_role_for_the_shell_and_leaves_the_list_ready() {
    let running = press(on_dev(), KeyCode::Enter).model;
    // Nothing else is asked for meanwhile.
    for code in [KeyCode::Enter, KeyCode::Char('o'), KeyCode::Down] {
        let ignored = press(running.clone(), code);
        assert_eq!(ignored.model.screen, running.screen, "{code:?}");
        assert!(ignored.effects.is_empty(), "{code:?}");
    }

    let stopped = press(running, KeyCode::Esc);
    assert!(matches!(
        stopped.effects.as_slice(),
        [TuiEffect::StopRequest]
    ));
    assert_eq!(stopped.model.screen, Screen::Home);
    assert_eq!(selected(&stopped.model), "dev");
    let again = press(stopped.model, KeyCode::Enter);
    assert!(matches!(
        again.effects.as_slice(),
        [TuiEffect::AssumeRole(_)]
    ));
}

#[test]
fn auto_open_exports_only_after_the_browser_step() {
    let assumed_role = tea_update(auto_open(), assumed("dev"));
    assert_eq!(
        console_url_effects(&assumed_role.effects),
        [(
            "ASIA123".to_string(),
            "secret".to_string(),
            Some("token".to_string())
        )]
    );
    assert!(exported(&assumed_role.effects).is_empty());

    // `Esc` while the console opens: the role that is there is dropped.
    let stopped = press(assumed_role.model.clone(), KeyCode::Esc);
    assert!(matches!(
        stopped.effects.as_slice(),
        [TuiEffect::StopRequest]
    ));
    assert_eq!(stopped.model.screen, Screen::Home);

    let signed_in = tea_update(assumed_role.model, url(Ok("https://signin.example/login")));
    assert!(matches!(
        signed_in.effects.as_slice(),
        [TuiEffect::OpenBrowser { url }] if url == "https://signin.example/login"
    ));
    let opened = tea_update(signed_in.model.clone(), browser(Ok(())));
    assert_eq!(exported(&opened.effects), ["dev"]);
    assert!(matches!(opened.model.screen, Screen::Success(_)));

    let failed = tea_update(signed_in.model, browser(Err("open failed")));
    assert_eq!(exported(&failed.effects), ["dev"]);
    assert!(!failed.model.should_exit);
    assert_eq!(
        failed.model.screen,
        Screen::Error(ErrorModel {
            message: "Failed to open the browser: open failed".into(),
            console_fallback: Some(ConsoleFallback {
                readonly: false,
                exported: true,
            }),
        })
    );
}

#[test]
fn auto_open_opens_nothing_for_a_profile_without_a_role() {
    let model = press(fixtures::iam_user(), KeyCode::Char('c')).model;
    let given = tea_update(press(model, KeyCode::Enter).model, assumed("default"));
    assert!(console_url_effects(&given.effects).is_empty());
    assert_eq!(exported(&given.effects), ["default"]);
    assert!(matches!(given.model.screen, Screen::Success(_)));
}

#[test]
fn a_console_url_that_fails_still_leaves_the_shell_its_role() {
    let assumed_role = tea_update(auto_open(), assumed("dev"));
    let failed = tea_update(assumed_role.model, url(Err("FEDERATION_FAILED: 500")));
    assert_eq!(exported(&failed.effects), ["dev"]);
    assert!(matches!(&failed.model.screen, Screen::Error(error)
        if error.message == "FEDERATION_FAILED: 500"));
}

#[test]
fn a_role_that_fails_exports_nothing() {
    let refused = || {
        TuiMessage::AssumeRoleCompleted(AssumeRoleResult {
            profile_name: "dev".into(),
            result: Err(AssumeRoleError::Failed {
                message: "STS_ACCESS_DENIED: no".into(),
            }),
        })
    };
    let shell = press(on_dev(), KeyCode::Enter).model;
    let console = press(on_dev(), KeyCode::Char('o')).model;
    for model in [shell, console] {
        let failed = tea_update(model, refused());
        assert!(failed.effects.is_empty(), "{:?}", failed.effects);
        assert!(matches!(failed.model.screen, Screen::Error(_)));
        assert_eq!(failed.model.opening, None);
    }
}

#[test]
fn the_list_stays_usable_while_a_console_opens() {
    let opening = press(on_dev(), KeyCode::Char('o')).model;
    assert_eq!(opening.screen, Screen::Home);
    let moved = press(opening, KeyCode::Down).model;
    assert_ne!(selected(&moved), "dev");

    // One request at a time, and the notice says how to get to the next.
    for code in [KeyCode::Enter, KeyCode::Char('o')] {
        let refused = press(moved.clone(), code);
        assert!(refused.effects.is_empty(), "{:?}", refused.effects);
        assert_eq!(
            refused.model.notice.as_deref(),
            Some("Esc first: the console for dev is opening")
        );
    }

    // What the person went on to is not closed under their hands.
    let help = press(moved.clone(), KeyCode::Char('?')).model;
    let help = tea_update(help, assumed("dev")).model;
    let help = tea_update(help, browser(Ok(()))).model;
    assert_eq!(help.screen, Screen::Help);
    assert_eq!(help.notice.as_deref(), Some("Opened console for dev"));
    assert_eq!(help.opening, None);

    let stopped = press(moved, KeyCode::Esc);
    assert!(matches!(
        stopped.effects.as_slice(),
        [TuiEffect::StopRequest]
    ));
    assert_eq!(stopped.model.opening, None);
}

#[test]
fn esc_leaves_a_search_before_it_stops_a_console() {
    let opening = press(on_dev(), KeyCode::Char('o')).model;
    let searching = press(press(opening, KeyCode::Char('/')).model, KeyCode::Char('d')).model;
    let left = press(searching, KeyCode::Esc);
    assert!(left.effects.is_empty(), "{:?}", left.effects);
    assert!(!left.model.list.searching);
    assert!(left.model.opening.is_some());
    let stopped = press(left.model, KeyCode::Esc);
    assert!(stopped.model.opening.is_none());
}

#[test]
fn open_console_uses_the_selected_role_without_exporting_and_returns_to_the_list() {
    let model = press(on_dev(), KeyCode::Char('r')).model;
    let started = press(model, KeyCode::Char('o'));
    assert!(matches!(
        started.effects.as_slice(),
        [TuiEffect::AssumeRole(effect)] if effect.profile_name == "dev" && effect.readonly
    ));
    let role = tea_update(started.model, assumed("dev"));
    assert_eq!(console_url_effects(&role.effects).len(), 1);
    assert!(
        !role
            .effects
            .iter()
            .any(|e| matches!(e, TuiEffect::WriteCredentials(_)))
    );
    // The rows are read again after the browser step, for the MFA session
    // the assume may have cached.
    assert!(matches!(role.effects.last(), Some(TuiEffect::LoadRows)));

    let federated = tea_update(
        role.model,
        TuiMessage::ConsoleUrlGenerated(ConsoleUrlResult {
            result: Ok("https://signin.example/login".into()),
        }),
    );
    assert!(matches!(federated.effects.as_slice(),
        [TuiEffect::OpenBrowser { url }] if url == "https://signin.example/login"));
    let failed = tea_update(
        federated.model.clone(),
        TuiMessage::BrowserOpened(BrowserOpenResult {
            result: Err("open failed".into()),
        }),
    );
    let text = buffer_text(&render_buffer(&failed.model, 120, 40));
    assert!(
        text.contains("open failed")
            // The launch was read-only, so the command it names is too.
            && text.contains("kurama console <PROFILE> --readonly --no-browser"),
        "{text}"
    );
    assert!(
        !text.contains("Credentials are ready for the shell"),
        "{text}"
    );

    let opened = tea_update(
        federated.model,
        TuiMessage::BrowserOpened(BrowserOpenResult { result: Ok(()) }),
    );
    assert_eq!(opened.model.screen, Screen::Home);
    assert_eq!(selected(&opened.model), "dev");
    assert_eq!(
        opened.model.notice.as_deref(),
        Some("Opened console for dev")
    );
    assert!(!opened.model.should_exit);
    assert!(!opened.model.mode.console_launch);
}

#[test]
fn cancelling_console_mfa_leaves_enter_as_a_shell_action() {
    let model = at(fixtures::loaded(), Kind::Aws, "sandbox-mfa");
    let started = press(model, KeyCode::Char('o'));
    let mfa = tea_update(started.model, needs_mfa("sandbox-mfa"));
    assert_eq!(mfa.model.screen, Screen::MfaInput);

    let mut typed = mfa.model.clone();
    for ch in "123456".chars() {
        typed = press(typed, KeyCode::Char(ch)).model;
    }
    let submitted = press(typed, KeyCode::Enter);
    assert!(
        matches!(submitted.effects.as_slice(), [TuiEffect::AssumeRole(effect)]
        if effect.mfa_token.as_deref() == Some("123456") && effect.profile_name == "sandbox-mfa")
    );
    let role = tea_update(submitted.model, assumed("sandbox-mfa"));
    assert_eq!(console_url_effects(&role.effects).len(), 1);
    assert!(
        !role
            .effects
            .iter()
            .any(|e| matches!(e, TuiEffect::WriteCredentials(_)))
    );

    let cancelled = press(mfa.model, KeyCode::Esc);
    assert_eq!(cancelled.model.screen, Screen::Home);
    let started = press(cancelled.model, KeyCode::Enter);
    let role = tea_update(started.model, assumed("sandbox-mfa"));
    assert!(console_url_effects(&role.effects).is_empty());
    assert!(
        role.effects
            .iter()
            .any(|e| matches!(e, TuiEffect::WriteCredentials(_)))
    );
}

#[test]
fn open_console_on_an_iam_user_explains_the_role_requirement_without_effects() {
    let result = press(fixtures::iam_user(), KeyCode::Char('o'));
    assert_eq!(result.model.screen, Screen::Home);
    assert!(
        result
            .model
            .notice
            .as_deref()
            .unwrap_or_default()
            .contains("role_arn")
    );
    assert!(result.effects.is_empty());
}

#[test]
fn the_console_opens_for_the_role_of_an_sso_profile() {
    use crate::shell::tui::tea::palette_items::model_items;

    let result = press(fixtures::sso(), KeyCode::Char('o'));
    assert!(result.model.opening.is_some());
    assert!(!result.effects.is_empty());
    let items = model_items(&fixtures::sso());
    let details: Vec<&str> = items
        .iter()
        .filter(|item| item.name.ends_with("corp-legacy"))
        .map(|item| item.detail.as_str())
        .collect();
    assert!(details.contains(&"sso account=111122223333 role=Reader"));
    assert!(details.contains(&"the AWS console in the browser"));
}

/// The console of `dev` opening in read-only mode, which was turned off
/// again after.
fn opening_readonly() -> TuiModel {
    let model = press(on_dev(), KeyCode::Char('r')).model;
    let model = press(model, KeyCode::Char('o')).model;
    press(model, KeyCode::Char('r')).model
}

#[test]
fn a_console_keeps_the_permissions_it_was_asked_for_with() {
    let asked = tea_update(opening_readonly(), needs_mfa("dev")).model;
    assert_eq!(asked.screen, Screen::MfaInput);
    let typed = "123456".chars().fold(asked, |model, digit| {
        press(model, KeyCode::Char(digit)).model
    });
    let resumed = press(typed, KeyCode::Enter);
    assert!(matches!(
        resumed.effects.as_slice(),
        [TuiEffect::AssumeRole(effect)] if effect.readonly
    ));

    let failed = tea_update(opening_readonly(), browser(Err("open failed")));
    assert!(matches!(&failed.model.screen, Screen::Error(error)
        if error.console_fallback == Some(ConsoleFallback { readonly: true, exported: false })));
}

/// The list is typed into while a console opens: what the console ends in
/// waits, or `q` would quit and Enter would dismiss it unread.
#[test]
fn what_a_console_ends_in_waits_for_the_search_to_end() {
    for (answer, notice) in [
        (needs_mfa("dev"), "The console needs an MFA code"),
        (url(Err("FEDERATION_FAILED: 500")), "Failed: Esc shows why"),
    ] {
        let model = press(on_dev(), KeyCode::Char('o')).model;
        let model = press(model, KeyCode::Char('/')).model;
        let model = press(model, KeyCode::Char('s')).model;
        let model = tea_update(model, answer).model;
        assert_eq!(model.screen, Screen::Home, "{notice}");
        assert!(buffer_text(&render_buffer(&model, 80, 24)).contains(notice));
        let model = press(model, KeyCode::Char('q')).model;
        assert!(!model.should_exit);
        assert_eq!(model.list.search.as_str(), "sq");
        let model = press(model, KeyCode::Enter).model;
        assert!(
            matches!(model.screen, Screen::MfaInput | Screen::Error(_)),
            "{notice}: {:?}",
            model.screen
        );
        assert!(model.next_screen.is_none());
    }
}

/// Leaving the screen would leave the request nobody to answer to, and its
/// browser window would open on top of the other command.
#[test]
fn nothing_leaves_the_screen_while_a_console_opens() {
    let model = press(on_dev(), KeyCode::Char('o')).model;
    let model = at(model, Kind::Db, "app");
    let refused = press(model, KeyCode::Enter);
    assert_eq!(refused.model.handoff, None);
    assert!(!refused.model.should_exit);
    assert_eq!(
        refused.model.notice.as_deref(),
        Some("Esc first: the console for dev is opening")
    );
    let stopped = press(refused.model, KeyCode::Esc).model;
    assert!(press(stopped, KeyCode::Enter).model.handoff.is_some());
}

/// `Esc` stops the console before it clears the search that was kept, and
/// the footer says so.
#[test]
fn the_footer_names_what_esc_does_first() {
    let mut model = press(on_dev(), KeyCode::Char('/')).model;
    for ch in "dev".chars() {
        model = press(model, KeyCode::Char(ch)).model;
    }
    let model = press(model, KeyCode::Enter).model;
    let model = press(model, KeyCode::Char('o')).model;
    let text = buffer_text(&render_buffer(&model, 80, 24));
    let footer = text.lines().last().unwrap();
    assert!(footer.contains("Esc stop"), "{footer}");
    let stopped = press(model, KeyCode::Esc).model;
    assert_eq!(stopped.list.search.as_str(), "dev");
    let text = buffer_text(&render_buffer(&stopped, 80, 24));
    assert!(text.lines().last().unwrap().contains("Esc clear"));
}

#[test]
fn s_opens_s3_with_the_selected_profile_unless_a_console_opens() {
    let result = press(on_dev(), KeyCode::Char('s'));
    let args = ["s3", "--aws-profile", "dev"].map(String::from).to_vec();
    assert_eq!(result.model.handoff, Some(Handoff::Run(vec![args])));
    assert!(matches!(result.effects.as_slice(), [TuiEffect::Exit]));

    let model = press(on_dev(), KeyCode::Char('o')).model;
    let result = press(model, KeyCode::Char('s'));
    assert_eq!(result.model.handoff, None);
    assert!(result.model.notice.unwrap().starts_with("Esc first"));
}
