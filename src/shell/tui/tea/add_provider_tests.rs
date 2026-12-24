//! Tests of the dialog that adds a provider: what each key and each answer
//! of the plan leads to.

use super::*;
use crate::domain::types::preset::find_preset;
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::provider_offers::offer_rows;
use crate::shell::tui::tea::update::tea_update;
use crossterm::event::KeyModifiers;

fn preset(id: &str) -> &'static Preset {
    find_preset(id).unwrap()
}

fn asks(id: &str, key: &str) -> TuiMessage {
    let input = preset(id).input(key).unwrap();
    let help = vec!["how to get it".into()];
    TuiMessage::ProviderPlanned(PlannedProvider::Asks { input, help })
}

fn previews() -> TuiMessage {
    let lines = (1..=30).map(|line| format!("line {line}")).collect();
    TuiMessage::ProviderPlanned(PlannedProvider::Previews(lines))
}

fn refuses(asked: Asked, why: &str) -> TuiMessage {
    let why = why.into();
    TuiMessage::ProviderPlanned(PlannedProvider::Refuses { asked, why })
}

/// The API tab with an API of the person's own.
fn home() -> TuiModel {
    let mut model = TuiModel::new(false, false);
    model.profiles.loading = false;
    model.tab = Tab::Api;
    model.sources.api.rows = vec![row("own", "-", Enter::Explain("no description".into()))];
    model
}

fn row(name: &str, state: &str, enter: Enter) -> SourceRow {
    SourceRow {
        name: name.into(),
        kind: "api",
        state: state.into(),
        active: false,
        details: Vec::new(),
        next: "Enter does it".into(),
        enter,
    }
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
    assert_eq!(palette.input.as_str(), "add linear-oauth");
    assert_eq!(back.model.screen, Screen::ProfileList);
    let model = press(back.model, KeyCode::Esc).model;
    assert!(model.palette.is_none());
    assert_eq!((model.screen, model.tab), (Screen::ProfileList, Tab::Api));
}

/// Forward again after `Esc`, each question has what was typed there, unless
/// that is the secret itself.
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
    assert_eq!(answered("ATATT-literal"), "");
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

/// What was typed in place of a reference is gone with the refusal, and is
/// in no debug output while it is there.
#[test]
fn a_literal_secret_is_kept_nowhere() {
    const LITERAL: &str = "ghp_typed_by_mistake";
    let model = tell(chosen("github"), asks("github", "secret"));
    let result = press(typed(model, LITERAL), KeyCode::Enter);
    let debug = format!("{:?} {:?}", result.model, result.effects);
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains(LITERAL), "{debug}");

    let secret = Asked::Input(preset("github").input("secret").unwrap());
    let model = tell(result.model, refuses(secret, "it is no reference"));
    let asked = question(&model);
    assert!(asked.input.is_empty());
    assert_eq!(asked.refusal.as_deref(), Some("it is no reference"));
    assert_eq!(asked.help, ["how to get it"]);
    assert!(dialog(&model).request().inputs["secret"].is_empty());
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

/// Both new rows are selected on their tabs; the one on screen is the one to
/// press Enter on first.
#[test]
fn the_new_row_with_the_first_thing_to_do_is_on_screen() {
    let run = |command: &str| Enter::Run(vec![command.into()]);
    let explain = || Enter::Explain("nothing".into());
    let added = |id: &str, api: SourceRow, auth: SourceRow, first_step| {
        let mut model = tell(chosen(id), previews());
        let own = || row("own", "-", explain());
        model.sources.api.rows = vec![own(), api];
        model.sources.auth.rows = vec![own(), auth];
        model.palette_files = Some(Default::default());
        let model = tell(model, TuiMessage::ProviderSaved(Ok(first_step)));
        assert!(model.palette.is_none() && model.palette_files.is_none());
        assert_eq!(model.sources.api.selected, 1);
        let said = match model.screen {
            Screen::ProfileList => model.notice.unwrap(),
            Screen::Explanation(why) => why,
            other => panic!("{other:?}"),
        };
        (model.tab, said, model.sources.auth.selected)
    };
    let api = |enter| row("google-sheets", "none", enter);
    let does_it = "Added. Enter does it".to_owned();
    assert_eq!(
        added(
            "google-sheets",
            api(run("api")),
            row("google", "none", run("login")),
            None
        ),
        (
            Tab::Auth,
            format!("{does_it}; then 3 shows its API google-sheets"),
            1
        )
    );
    assert_eq!(
        added(
            "google-sheets",
            api(run("api")),
            row("google", "valid (1h)", run("login")),
            None
        ),
        (Tab::Api, does_it.clone(), 0)
    );
    let token = || row("github", "not_checked", explain());
    let github = row("github", "not_checked", run("api"));
    assert_eq!(
        added("github", github, token(), None),
        (Tab::Api, does_it, 0)
    );
    // Without a description Enter has nothing to open.
    let slack = || row("slack", "not_checked", explain());
    let call = "Added. Call it from a shell:\n\n  kurama api slack /auth.test".to_owned();
    assert_eq!(added("slack", slack(), token(), None), (Tab::Api, call, 0));
    // What the call would fail without comes first.
    let github = row("github", "not_checked", run("api"));
    for (id, api, then) in [
        (
            "slack",
            slack(),
            "call it from a shell:\n\n  kurama api slack /auth.test",
        ),
        ("github", github, "Enter does it"),
    ] {
        let said = added(id, api, token(), Some("get op")).1;
        assert_eq!(said, format!("Added. First get op\n\nThen {then}"));
    }
}

/// A tab with nothing of its own offers every provider, Enter on one opens
/// the dialog, and `Esc` is back on its row.
#[test]
fn an_offered_provider_is_set_up_with_enter() {
    let mut model = home();
    model.sources.api.rows = offer_rows("api");
    model.sources.api.selected = 5;
    let result = press(model, KeyCode::Enter);
    let id = dialog(&result.model).preset.id;
    assert_eq!(planned_request(&result), PresetRequest::default());
    let model = press(tell(result.model, asks(id, "secret")), KeyCode::Esc).model;
    assert_eq!(model.screen, Screen::ProfileList);
    assert_eq!(model.sources.api.rows[model.sources.api.selected].name, id);
    assert!(model.palette.is_none());
}

/// `a` is the palette with the action typed: it lists every provider, and
/// taking the word away everything else.
#[test]
fn a_offers_every_provider_on_the_tabs_they_are_added_to() {
    use crate::domain::types::preset::PRESETS;
    for tab in [Tab::Aws, Tab::Auth, Tab::Api, Tab::Db, Tab::Data, Tab::S3] {
        let mut model = home();
        model.tab = tab;
        model.sources.auth.rows = offer_rows("auth");
        let palette = press(model, KeyCode::Char('a')).model.palette;
        if matches!(tab, Tab::Auth | Tab::Api) {
            let palette = palette.unwrap();
            assert_eq!(palette.input.as_str(), "add ");
            let listed = palette.matches.iter().map(|index| &palette.items[*index]);
            let names: Vec<&str> = listed.map(|item| item.name.as_str()).collect();
            let adds = PRESETS.iter().map(|preset| format!("add {}", preset.id));
            assert_eq!(names[..PRESETS.len()], adds.collect::<Vec<_>>());
        } else {
            assert!(palette.is_none(), "{tab:?}");
        }
    }
}

/// What could be connected is not a reason to open on its tab.
#[test]
fn a_machine_with_nothing_opens_on_no_offer() {
    let mut model = home();
    model.tab = Tab::Aws;
    let mut sources = model.sources.clone();
    sources.auth.rows = offer_rows("auth");
    sources.api.rows = offer_rows("api");
    let loaded = |model, sources: &crate::shell::tui::tea::sources::Sources| {
        tell(model, TuiMessage::SourcesLoaded(sources.clone())).tab
    };
    assert_eq!(loaded(model.clone(), &sources), Tab::Aws);
    sources.db.rows = vec![row("./app.sqlite", "found here", Enter::Run(Vec::new()))];
    assert_eq!(loaded(model, &sources), Tab::Db);
}
