//! Tests of the dialog that connects a provider: what each key and each answer
//! of the plan leads to.

use super::*;
use crate::domain::types::preset::find_preset;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::update::tea_update;
use crate::shell::tui::testing::fixtures;
use crossterm::event::KeyModifiers;

fn preset(id: &str) -> &'static Preset {
    find_preset(id).unwrap()
}

fn asks(id: &str, key: &str) -> TuiMessage {
    let input = preset(id).input(key).unwrap();
    TuiMessage::ProviderPlanned(PlannedProvider::Asks {
        input,
        help: vec!["how to get it".into()],
        kept_in: Some("login keychain"),
    })
}

fn previews() -> TuiMessage {
    previews_to_try(None)
}

fn previews_to_try(host: Option<&str>) -> TuiMessage {
    TuiMessage::ProviderPlanned(PlannedProvider::Previews {
        lines: (1..=30).map(|line| format!("line {line}")).collect(),
        tries_at: host.map(str::to_owned),
    })
}

fn refuses(asked: Asked, why: &str) -> TuiMessage {
    let why = why.into();
    TuiMessage::ProviderPlanned(PlannedProvider::Refuses { asked, why })
}

/// An API of the person's own and what can be connected.
fn home() -> TuiModel {
    let config = "[api.own]\nbase_url = 'https://own.example'\n";
    fixtures::home(config, Default::default())
}

fn selected(model: &TuiModel) -> &str {
    &model.list.selected_row().unwrap().id.name
}

fn press(model: TuiModel, code: KeyCode) -> UpdateResult {
    tea_update(model, TuiMessage::Key(KeyEvent::from(code)))
}

/// `Ctrl-S`.
fn saves(model: TuiModel) -> UpdateResult {
    let key = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    tea_update(model, TuiMessage::Key(key))
}

fn typed(model: TuiModel, text: &str) -> TuiModel {
    text.chars()
        .fold(model, |model, c| press(model, KeyCode::Char(c)).model)
}

fn tell(model: TuiModel, message: TuiMessage) -> TuiModel {
    let result = tea_update(model, message);
    assert!(result.effects.is_empty(), "{:?}", result.effects);
    result.model
}

/// The request Enter asks a plan for.
fn planned_request(result: &UpdateResult) -> PresetRequest {
    match result.effects.as_slice() {
        [TuiEffect::PlanProvider { request, .. }] => request.clone(),
        other => panic!("{other:?}"),
    }
}

fn dialog(model: &TuiModel) -> &AddProvider {
    match &model.screen {
        Screen::AddProvider(dialog) => dialog,
        other => panic!("{other:?}"),
    }
}

fn question(model: &TuiModel) -> &Question {
    match &dialog(model).step {
        Step::Ask(question) => question,
        other => panic!("{other:?}"),
    }
}

/// `id` chosen by its name in the palette `a` opens.
fn chosen(id: &str) -> TuiModel {
    let model = typed(press(home(), KeyCode::Char('a')).model, id);
    let result = press(model, KeyCode::Enter);
    assert_eq!(planned_request(&result), PresetRequest::default());
    assert_eq!(dialog(&result.model).preset.id, id);
    result.model
}

#[test]
fn each_answer_asks_for_a_plan_with_the_ones_before_it() {
    let model = tell(chosen("jira"), asks("jira", "secret"));
    assert_eq!(question(&model).help, ["how to get it"]);
    // Nothing typed, nothing to plan.
    let nothing = press(typed(model.clone(), " "), KeyCode::Enter);
    assert!(nothing.effects.is_empty());

    // Spaces around a pasted reference are not part of it.
    let result = press(typed(model, " op://V/i/f "), KeyCode::Enter);
    let request = planned_request(&result);
    assert_eq!(request.inputs["secret"], "op://V/i/f");
    let model = tell(result.model, asks("jira", "site"));
    let result = press(typed(model, "acme"), KeyCode::Enter);
    let request = planned_request(&result);
    assert_eq!(
        (&*request.inputs["secret"], &*request.inputs["site"]),
        ("op://V/i/f", "acme")
    );

    let model = tell(result.model, previews());
    // The Enter that gave the last answer may come twice.
    let again = press(model, KeyCode::Enter);
    assert!(again.effects.is_empty(), "{:?}", again.effects);
    assert!(matches!(
        saves(again.model).effects.as_slice(),
        [TuiEffect::SaveProvider]
    ));
}

#[test]
fn esc_goes_one_step_back_and_then_out_of_the_dialog() {
    let model = tell(chosen("linear-oauth"), asks("linear-oauth", "client_id"));
    let model = press(typed(model, "abc"), KeyCode::Enter).model;
    let model = tell(model, asks("linear-oauth", "client_secret"));
    let model = press(typed(model, "op://V/i/f"), KeyCode::Enter).model;
    let model = tell(model, previews());

    // Nothing is typed on the preview, so `q` does what `Esc` does.
    let mut back = press(model, KeyCode::Char('q'));
    for (key, text) in [("client_secret", "op://V/i/f"), ("client_id", "abc")] {
        assert!(back.effects.is_empty());
        let asked = question(&back.model);
        assert_eq!(asked.input.as_str(), text);
        assert!(matches!(asked.asked, Asked::Input(input) if input.key == key));
        // What was asked after it is no longer answered.
        let again = press(back.model.clone(), KeyCode::Enter);
        assert_eq!(
            planned_request(&again).inputs.len(),
            1 + usize::from(key == "client_secret")
        );
        back = press(back.model, KeyCode::Esc);
    }
    // The palette is open again on the provider it was chosen from.
    let palette = back.model.palette.as_ref().unwrap();
    assert_eq!(palette.input.as_str(), "connect linear-oauth");
    assert_eq!(back.model.screen, Screen::Home);
    let model = press(back.model, KeyCode::Esc).model;
    assert!(model.palette.is_none());
    assert_eq!((selected(&model), &model.screen), ("own", &Screen::Home));
}

/// Forward again after `Esc`, each question has what was typed there.
#[test]
fn what_was_typed_is_there_when_a_question_is_asked_again() {
    let answered = |secret: &str| {
        let model = tell(chosen("jira"), asks("jira", "site"));
        let model = press(typed(model, "acme"), KeyCode::Enter).model;
        let model = tell(model, asks("jira", "secret"));
        let model = press(typed(model, secret), KeyCode::Esc).model;
        assert_eq!(question(&model).input.as_str(), "acme");
        let model = press(typed(model, "2"), KeyCode::Enter).model;
        let model = tell(model, asks("jira", "secret"));
        question(&model).input.as_str().to_owned()
    };
    assert_eq!(answered("op://V/i"), "op://V/i");
    assert_eq!(answered("\"op://V/i/f\""), "\"op://V/i/f\"");
    assert_eq!(answered("ATATT-key"), "ATATT-key");
}

#[test]
fn every_character_is_typed_and_ctrl_c_quits() {
    let model = tell(chosen("github"), asks("github", "secret"));
    let model = typed(model, "q:?/1a");
    assert_eq!(question(&model).input.as_str(), "q:?/1a");
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    let model = tea_update(model, TuiMessage::Key(ctrl_c)).model;
    assert!(model.should_exit);
}

const KEY: &str = "ghp_a_pasted_key";

/// A key pasted for GitHub, up to a preview that would try it.
fn pasted_for_github() -> TuiModel {
    let model = tell(chosen("github"), asks("github", "secret"));
    // With the white space it was copied with.
    let result = press(typed(model, &format!(" {KEY} ")), KeyCode::Enter);
    assert_eq!(
        planned_request(&result).inputs["secret"],
        "keychain://github"
    );
    tell(result.model, previews_to_try(Some("api.github.com")))
}

/// The key is in the model alone: what is planned names it, and nothing that
/// can be logged shows it.
#[test]
fn a_pasted_key_is_tried_before_the_save_and_leaves_the_model_with_neither() {
    let result = saves(pasted_for_github());
    assert!(matches!(result.effects.as_slice(), [TuiEffect::TryKey]));
    let key = dialog(&result.model).pasted_key().unwrap();
    assert_eq!(key.expose(), KEY);
    let debug = format!("{:?} {:?}", result.model, result.effects);
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains(KEY), "{debug}");

    // Once, however often it is pressed; `Esc` stops it.
    let again = saves(result.model);
    assert!(again.effects.is_empty(), "{:?}", again.effects);
    let stopped = press(again.model.clone(), KeyCode::Esc);
    assert!(matches!(
        stopped.effects.as_slice(),
        [TuiEffect::StopRequest]
    ));
    assert!(matches!(dialog(&stopped.model).step, Step::Preview { .. }));
    let retried = saves(stopped.model);
    assert!(matches!(retried.effects.as_slice(), [TuiEffect::TryKey]));

    let works = TuiMessage::KeyTried(Ok(Proof::Works(200)));
    let saved = tea_update(again.model, works);
    assert!(matches!(
        saved.effects.as_slice(),
        [TuiEffect::SaveProvider]
    ));
    let config = "[auth.github]\nkind = 'token'\ntoken = 'keychain://github'\n\
        [api.github]\nbase_url = 'https://api.github.com'\nauth = 'github'\nopenapi = '/g.json'";
    let model = tell(
        read_again(saved.model, config, "github"),
        TuiMessage::ProviderSaved(Ok(None)),
    );
    assert_eq!(said(model), "Connected. Enter opens the explorer");
}

/// The rows as they are after a save that left `config`.
fn read_again(mut model: TuiModel, config: &str, signed_in: &str) -> TuiModel {
    let facts = fixtures::sources(config, signed_in);
    model.list.rows = fixtures::home(config, facts).list.rows;
    model
}

/// What the home screen says once the dialog is gone.
fn said(model: TuiModel) -> String {
    match model.screen {
        Screen::Home => model.notice.unwrap(),
        Screen::Explanation(why) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_key_is_gone_and_another_one_is_asked_for() {
    let model = tell(chosen("jira"), asks("jira", "secret"));
    let model = press(typed(model, KEY), KeyCode::Enter).model;
    let model = tell(model, asks("jira", "site"));
    let model = press(typed(model, "acme"), KeyCode::Enter).model;
    let model = tell(model, previews_to_try(Some("acme.atlassian.net")));
    let refused = TuiMessage::KeyTried(Ok(Proof::Refused("it refused that token".into())));
    let model = tell(saves(model).model, refused);
    let asked = question(&model);
    assert!(asked.input.is_empty());
    assert_eq!(asked.refusal.as_deref(), Some("it refused that token"));
    assert_eq!(asked.help, ["how to get it"]);
    assert!(dialog(&model).pasted_key().is_none());

    let result = press(typed(model, "ghp_another"), KeyCode::Enter);
    let model = tell(result.model, asks("jira", "site"));
    assert_eq!(question(&model).input.as_str(), "acme");
}

/// A provider that did not answer says nothing of the key: the same one can
/// be tried again.
#[test]
fn a_key_that_could_not_be_tried_is_not_saved_and_not_lost() {
    let tried = TuiMessage::KeyTried(Err("no network".into()));
    let model = tell(saves(pasted_for_github()).model, tried);
    assert_eq!(dialog(&model).step, Step::Failed("no network".into()));
    let again = press(model, KeyCode::Enter);
    assert_eq!(
        planned_request(&again).inputs["secret"],
        "keychain://github"
    );
    assert_eq!(dialog(&again.model).pasted_key().unwrap().expose(), KEY);
}

/// What nothing can try is saved at once, and not said to work.
#[test]
fn a_key_nothing_can_try_is_saved_and_said_to_be_untried() {
    let model = tell(
        chosen("linear-oauth"),
        asks("linear-oauth", "client_secret"),
    );
    let model = press(typed(model, KEY), KeyCode::Enter).model;
    let result = saves(tell(model, previews()));
    assert!(matches!(
        result.effects.as_slice(),
        [TuiEffect::SaveProvider]
    ));
    let config = "[auth.linear-oauth]\nkind = 'oauth'\ngrant_type = 'authorization_code'\n\
        client_id = 'k'\nclient_secret = 'keychain://linear-oauth'\n\
        auth_url = 'https://linear.app/a'\ntoken_url = 'https://api.linear.app/t'\n\
        [api.linear-oauth]\nbase_url = 'https://api.linear.app'\nauth = 'linear-oauth'\n\
        graphql = '/graphql'";
    let model = tell(
        read_again(result.model, config, "linear-oauth"),
        TuiMessage::ProviderSaved(Ok(None)),
    );
    assert_eq!(
        said(model),
        "Saved; nothing has tried the client secret yet.\n\nEnter opens the explorer"
    );
}

/// Where nothing keeps a key, one is refused here: it does not reach a plan.
#[test]
fn a_key_without_a_store_is_discarded() {
    let model = tell(
        chosen("github"),
        TuiMessage::ProviderPlanned(PlannedProvider::Asks {
            input: preset("github").input("secret").unwrap(),
            help: vec!["how to get it".into()],
            kept_in: None,
        }),
    );
    let result = press(typed(model, KEY), KeyCode::Enter);
    assert!(result.effects.is_empty(), "{:?}", result.effects);
    let asked = question(&result.model);
    assert!(asked.input.is_empty());
    assert_eq!(asked.refusal.as_deref(), Some(NOT_KEPT));
}

/// The name of a second account comes after its key.
#[test]
fn a_key_is_named_by_the_source_it_ends_up_in() {
    let model = tell(chosen("github"), asks("github", "secret"));
    let model = press(typed(model, KEY), KeyCode::Enter).model;
    let model = tell(model, refuses(Asked::AuthName, "it is taken"));
    let result = press(typed(model, "-work"), KeyCode::Enter);
    assert_eq!(
        planned_request(&result).inputs["secret"],
        "keychain://github-work"
    );
}

#[test]
fn a_taken_name_is_asked_for_before_anything_else() {
    let model = tell(chosen("github"), refuses(Asked::ApiName, "it is taken"));
    let asked = question(&model);
    assert_eq!(asked.input.as_str(), "github");
    assert_eq!(asked.refusal.as_deref(), Some("it is taken"));

    // The check of `--as`, without a plan.
    let refused = press(typed(model, "!"), KeyCode::Enter);
    assert!(refused.effects.is_empty());
    let asked = question(&refused.model);
    assert_eq!(asked.input.as_str(), "github!");
    assert!(asked.refusal.as_ref().unwrap().contains("letters, digits"));

    let model = typed(press(refused.model, KeyCode::Backspace).model, "-work");
    let result = press(model, KeyCode::Enter);
    let request = planned_request(&result);
    // A second account signs in with a credential of its own.
    assert_eq!(request.api_name.as_deref(), Some("github-work"));
    assert_eq!(request.auth_name.as_deref(), Some("github-work"));

    // That name can be taken as well.
    let model = tell(result.model, refuses(Asked::AuthName, "so is this"));
    assert_eq!(question(&model).input.as_str(), "github-work");
    let request = planned_request(&press(typed(model, "2"), KeyCode::Enter));
    assert_eq!(request.api_name.as_deref(), Some("github-work"));
    assert_eq!(request.auth_name.as_deref(), Some("github-work2"));
}

/// The checks of the whole file name an answer given two questions before.
#[test]
fn an_answer_refused_later_is_asked_for_again_and_the_others_stay() {
    let mut model = chosen("jira");
    for (key, text) in [
        ("secret", "op://V/i/f"),
        ("site", "my site"),
        ("email", "a@b"),
    ] {
        model = tell(model, asks("jira", key));
        model = press(typed(model, text), KeyCode::Enter).model;
    }
    let site = Asked::Input(preset("jira").input("site").unwrap());
    let model = tell(model, refuses(site, "it is not a URL"));
    assert_eq!(question(&model).input.as_str(), "my site");
    let model = (0.."my site".len()).fold(model, |model, _| press(model, KeyCode::Backspace).model);
    let request = planned_request(&press(typed(model, "acme"), KeyCode::Enter));
    let inputs: Vec<&str> = request.inputs.values().map(String::as_str).collect();
    assert_eq!(inputs, ["a@b", "op://V/i/f", "acme"]);
}

#[test]
fn the_preview_scrolls_to_its_last_line_and_back() {
    let model = tell(chosen("github"), previews());
    let scroll = |model: &TuiModel| match dialog(model).step {
        Step::Preview { scroll, .. } => scroll,
        ref other => panic!("{other:?}"),
    };
    let model = press(model, KeyCode::End).model;
    assert_eq!(scroll(&model), 29);
    let model = press(press(model, KeyCode::Down).model, KeyCode::Up).model;
    assert_eq!(scroll(&model), 28);
}

#[test]
fn a_save_that_failed_is_planned_again_or_left() {
    let model = tell(chosen("github"), asks("github", "secret"));
    let model = press(typed(model, "op://V/i/f"), KeyCode::Enter).model;
    let model = saves(tell(model, previews())).model;
    let model = tell(model, TuiMessage::ProviderSaved(Err("no room".into())));
    assert_eq!(dialog(&model).step, Step::Failed("no room".into()));

    let again = press(model.clone(), KeyCode::Enter);
    assert_eq!(planned_request(&again).inputs["secret"], "op://V/i/f");
    let back = press(model, KeyCode::Esc).model;
    assert_eq!(question(&back).input.as_str(), "op://V/i/f");
}

/// Its row is selected, and what is said is what Enter does there: for one
/// that needs a login, the login first.
#[test]
fn the_new_api_is_selected_and_says_what_to_do_first() {
    const LOGIN: &str = "kind = 'oauth'\ngrant_type = 'authorization_code'\nclient_id = 'k'\n\
        auth_url = 'https://p.example/a'\ntoken_url = 'https://p.example/t'";
    const KEY: &str = "kind = 'token'\ntoken = 'op://V/i/f'";
    let added = |id: &str, auth: &str, openapi: &str, signed_in: &str, first_step| {
        let config = format!(
            "[api.own]\nbase_url = 'https://own.example'\n[auth.main]\n{auth}\n\
             [api.{id}]\nbase_url = 'https://p.example'\nauth = 'main'\n{openapi}"
        );
        let mut model = read_again(tell(chosen(id), previews()), &config, signed_in);
        model.palette_files = Some(Default::default());
        let model = tell(model, TuiMessage::ProviderSaved(Ok(first_step)));
        assert!(model.palette.is_none() && model.palette_files.is_none());
        assert_eq!(selected(&model), id);
        said(model)
    };
    let described = "openapi = '/p.json'";
    assert_eq!(
        added("google-sheets", LOGIN, described, "", None),
        "Saved. Enter logs in, then explores it"
    );
    let opens = "Saved. Enter opens the explorer";
    assert_eq!(
        added("google-sheets", LOGIN, described, "main", None),
        opens
    );
    assert_eq!(added("github", KEY, described, "", None), opens);
    assert_eq!(
        added("slack", LOGIN, "", "", None),
        "Saved. Enter logs in, then shows the call"
    );
    // Without a description Enter has nothing to open.
    let call = "call it from a shell:\n\n  kurama api slack /auth.test";
    assert_eq!(
        added("slack", KEY, "", "", None),
        format!("Saved. C{}", &call[1..])
    );
    // What the call would fail without comes first.
    for (id, openapi, then) in [
        ("slack", "", call),
        ("github", described, "Enter opens the explorer"),
    ] {
        let said = added(id, KEY, openapi, "", Some("get op"));
        assert_eq!(said, format!("Saved. First get op\n\nThen {then}"));
    }
}

/// A provider that is not connected has a row, Enter on it opens the
/// dialog, and `Esc` is back on it.
#[test]
fn a_provider_is_set_up_with_enter_on_its_row() {
    let model = fixtures::at(home(), Kind::Api, "github");
    let result = press(model, KeyCode::Enter);
    let id = dialog(&result.model).preset.id;
    assert_eq!(id, "github");
    assert_eq!(planned_request(&result), PresetRequest::default());
    let model = press(tell(result.model, asks(id, "secret")), KeyCode::Esc).model;
    assert_eq!((selected(&model), &model.screen), (id, &Screen::Home));
    assert!(model.palette.is_none());
}

/// `a` is the palette with the action typed: it lists every provider, also
/// one that is connected, and taking the word away everything else.
#[test]
fn a_offers_all_there_is_to_connect_also_what_is_connected() {
    use crate::domain::types::preset::PRESETS;
    let model = fixtures::loaded();
    let github = model
        .list
        .shown()
        .into_iter()
        .find(|row| row.id.name == "github");
    assert!(github.is_some_and(|row| !row.connects()));
    let palette = press(model, KeyCode::Char('a')).model.palette.unwrap();
    assert_eq!(palette.input.as_str(), "connect ");
    let listed = palette.matches.iter().map(|index| &palette.items[*index]);
    let names: Vec<&str> = listed.map(|item| item.name.as_str()).collect();
    let every = std::iter::once("aws").chain(PRESETS.iter().map(|preset| preset.id));
    let every: Vec<_> = every.map(|name| format!("connect {name}")).collect();
    assert_eq!(names[..every.len()], every);
}
