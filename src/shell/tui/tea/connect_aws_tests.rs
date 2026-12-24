//! Tests of the dialog that connects AWS: what each key and each answer leads
//! to.

use super::*;
use crate::shell::tui::tea::rows::HomeRow;
use crate::shell::tui::testing::connect_aws as fixtures;
use crate::shell::tui::testing::fixtures::{loaded, opening_console, profile_row};
use fixtures::{CLASSIC, accounts, answered, ctrl, portal, press, roles, typed};

fn dialog(model: &TuiModel) -> &ConnectAws {
    match &model.screen {
        Screen::ConnectAws(dialog) => dialog,
        other => panic!("{other:?}"),
    }
}

fn asked(result: &UpdateResult) -> &ConnectAwsEffect {
    match result.effects.as_slice() {
        [TuiEffect::ConnectAws(effect)] => effect,
        other => panic!("{other:?}"),
    }
}

fn find_portal(model: TuiModel) -> StartUrl {
    match asked(&press(model, KeyCode::Enter)) {
        ConnectAwsEffect::FindPortal(start) => start.clone(),
        other => panic!("{other:?}"),
    }
}

fn refusal(model: &TuiModel) -> &str {
    match &dialog(model).step {
        Step::StartUrl {
            refusal: Some(why), ..
        }
        | Step::Region { refusal: Some(why) } => why,
        other => panic!("{other:?}"),
    }
}

/// Signed in, with the roles of these accounts read.
fn choosing(names: &[&str]) -> UpdateResult {
    let accounts = accounts(names);
    let roles = roles(&accounts);
    let model = answered(
        fixtures::reading(),
        ConnectAwsAnswer::Accounts(Ok(accounts)),
    )
    .model;
    answered(model, ConnectAwsAnswer::Roles(roles, vec![]))
}

#[test]
fn a_start_url_with_a_region_leads_straight_to_the_browser() {
    let model = typed(
        fixtures::start_url(),
        " ssoins-1.portal.eu-west-1.app.aws/#/ ",
    );
    let start = find_portal(model.clone());
    assert_eq!(start.url, "https://ssoins-1.portal.eu-west-1.app.aws");
    assert_eq!(start.region.as_deref(), Some("eu-west-1"));

    let left = answered(model, ConnectAwsAnswer::Portal(Ok(Some(portal()))));
    let handoff = Handoff::ConnectAws {
        portal: portal(),
        force: false,
    };
    assert_eq!(left.model.handoff, Some(handoff));
    assert!(left.model.should_exit);

    // No region to correct: the start URL is asked for again.
    let mut model = left.model;
    let Screen::ConnectAws(open) = &mut model.screen else {
        panic!("closed");
    };
    open.refuse_sign_in(Some("refused".into()));
    assert!(matches!(dialog(&model).step, Step::StartUrl { .. }));
    assert_eq!(refusal(&model), "refused");
}

#[test]
fn a_classic_start_url_asks_for_the_region_until_there_is_a_login() {
    let model = typed(fixtures::start_url(), CLASSIC);
    assert_eq!(find_portal(model).region, None);

    let model = typed(fixtures::region(), "ireland");
    let refused = press(model, KeyCode::Enter);
    assert!(refused.effects.is_empty());
    assert!(refusal(&refused.model).contains("eu-west-1"));
    let model = press(refused.model, ctrl('u')).model;
    let start = find_portal(typed(model, "eu-west-1"));
    assert_eq!(start.region.as_deref(), Some("eu-west-1"));

    // The answer of the wrong region, over the region that was asked in.
    let model = fixtures::region_refused();
    assert!(refusal(&model).contains("gave no login"));
    assert_eq!(dialog(&model).region.as_str(), "us-east-1");
    // One the file had is asked for too, once it leads nowhere.
    let mut model = typed(fixtures::start_url(), CLASSIC);
    model = answered(model, ConnectAwsAnswer::Portal(Ok(Some(portal())))).model;
    let Screen::ConnectAws(open) = &mut model.screen else {
        panic!("closed");
    };
    open.refuse_sign_in(None);
    assert!(refusal(&model).starts_with(STOPPED) && refusal(&model).contains("region"));
    assert_eq!(dialog(&model).region.as_str(), "us-east-1");
}

#[test]
fn what_is_no_start_url_stays_to_be_corrected() {
    let model = typed(fixtures::start_url(), "http://corp.awsapps.com/start");
    let refused = press(model, KeyCode::Enter);
    assert!(refused.effects.is_empty());
    assert!(refusal(&refused.model).contains("https://"));
    assert_eq!(
        dialog(&refused.model).start_url.as_str(),
        "http://corp.awsapps.com/start"
    );
}

#[test]
fn one_role_is_not_asked_about() {
    let accounts = accounts(&["prod"]);
    let role = roles(&accounts)[..1].to_vec();
    let model = answered(
        fixtures::reading(),
        ConnectAwsAnswer::Accounts(Ok(accounts)),
    )
    .model;
    let read = answered(model, ConnectAwsAnswer::Roles(role.clone(), vec![]));
    let plan = ConnectAwsEffect::PlanProfiles {
        portal: portal(),
        roles: role,
    };
    assert_eq!(asked(&read), &plan);
    // Two are.
    let two = choosing(&["prod"]);
    assert!(two.effects.is_empty());
    assert_eq!(dialog(&two.model).step, Step::Pick);
}

#[test]
fn the_roles_can_be_chosen_while_more_are_read() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let reading = answered(
        fixtures::reading(),
        ConnectAwsAnswer::Accounts(Ok(accounts(&names))),
    );
    let ConnectAwsEffect::ListRoles { accounts: some, .. } = asked(&reading) else {
        panic!("{:?}", reading.effects);
    };
    assert_eq!(*some, accounts(&names)[..5]);
    let some = roles(some);
    let first = answered(reading.model, ConnectAwsAnswer::Roles(some, vec![]));
    assert_eq!(dialog(&first.model).step, Step::Pick);
    let ConnectAwsEffect::ListRoles { accounts: rest, .. } = asked(&first) else {
        panic!("{:?}", first.effects);
    };
    // The answer finds the preview open, or the dialog at its start again.
    let rest = roles(rest);
    let preview = answered(
        fixtures::preview(),
        ConnectAwsAnswer::Roles(rest.clone(), vec![]),
    );
    assert!(matches!(dialog(&preview.model).step, Step::Preview { .. }));
    let late = answered(fixtures::start_url(), ConnectAwsAnswer::Roles(rest, vec![]));
    assert!(late.effects.is_empty());
    assert_eq!(dialog(&late.model).picker.count(), 0);
}

#[test]
fn enter_takes_the_marked_roles_or_the_selected_one() {
    let chosen = |model: TuiModel| match asked(&press(model, KeyCode::Enter)) {
        ConnectAwsEffect::PlanProfiles { roles, .. } => roles.len(),
        other => panic!("{other:?}"),
    };
    let model = choosing(&["prod", "dev"]).model;
    assert_eq!(chosen(model.clone()), 1);
    let model = press(press(model, KeyCode::Tab).model, KeyCode::Down).model;
    assert_eq!(chosen(press(model, KeyCode::Tab).model), 2);
    // Nothing found, nothing marked: nothing to go on with.
    let nothing = typed(choosing(&["prod"]).model, "zzz");
    assert!(press(nothing, KeyCode::Enter).effects.is_empty());
}

#[test]
fn a_login_that_lists_nothing_is_made_again() {
    for answer in [
        ConnectAwsAnswer::Accounts(Ok(vec![])),
        ConnectAwsAnswer::Accounts(Err("refused".into())),
    ] {
        let model = answered(fixtures::reading(), answer).model;
        assert!(matches!(dialog(&model).step, Step::Failed(_)));
        let again = press(model, KeyCode::Enter).model.handoff;
        assert!(matches!(
            again,
            Some(Handoff::ConnectAws { force: true, .. })
        ));
    }
    let model = answered(
        fixtures::reading(),
        ConnectAwsAnswer::Accounts(Ok(accounts(&["prod"]))),
    );
    let refused = ConnectAwsAnswer::Roles(vec![], vec!["Rate exceeded".into()]);
    let model = answered(model.model, refused).model;
    assert_eq!(dialog(&model).step, Step::Failed("Rate exceeded".into()));
}

/// The browser may be signed in as somebody else, and a login may end while the
/// roles are read.
#[test]
fn ctrl_r_among_the_roles_makes_a_new_login() {
    let model = press(fixtures::pick(), KeyCode::Tab).model;
    let again = press(model, ctrl('r')).model;
    assert_eq!(
        again.handoff,
        Some(Handoff::ConnectAws {
            portal: portal(),
            force: true
        })
    );
    // One role alone is not asked about: its lines are the first thing shown.
    let from_the_lines = press(fixtures::preview(), ctrl('r')).model.handoff;
    assert_eq!(from_the_lines, again.handoff);
    // Nothing of the one before stays to be chosen.
    let read = answered(again, ConnectAwsAnswer::SignedIn);
    assert_eq!(dialog(&read.model).picker, RolePicker::default());
    assert!(matches!(asked(&read), ConnectAwsEffect::ListAccounts(_)));
    // A letter of the search without Ctrl.
    let typed = typed(fixtures::pick(), "r");
    assert_eq!(dialog(&typed).picker.search.as_str(), "r");
}

#[test]
fn only_ctrl_s_writes_and_the_new_row_is_selected() {
    let preview = fixtures::preview();
    assert!(press(preview.clone(), KeyCode::Enter).effects.is_empty());
    assert!(
        press(preview.clone(), KeyCode::Char('s'))
            .effects
            .is_empty()
    );
    let saving = press(preview, ctrl('s'));
    assert_eq!(asked(&saving), &ConnectAwsEffect::SaveProfiles);

    let mut model = saving.model;
    let new = HomeRow {
        next: "Enter gets it".into(),
        ..profile_row("data-platform-admin")
    };
    model.list.rows.push(new);
    let saved = answered(model.clone(), ConnectAwsAnswer::Saved(Ok(()))).model;
    assert_eq!(saved.screen, Screen::Home);
    assert_eq!(
        saved.list.selected_row().unwrap().id.name,
        "data-platform-admin"
    );
    assert_eq!(saved.notice.as_deref(), Some("Saved. Enter gets it"));

    // Not written: try again with the same roles.
    let failed = answered(model, ConnectAwsAnswer::Saved(Err("changed".into()))).model;
    let again = press(failed, KeyCode::Enter);
    assert!(matches!(
        asked(&again),
        ConnectAwsEffect::PlanProfiles { roles, .. } if roles.len() == 2
    ));
}

#[test]
fn a_role_that_has_its_profile_is_only_selected() {
    let mut model = fixtures::pick();
    model.list.rows.push(profile_row("mine"));
    let planned = PlannedProfiles {
        path: "~/.aws/config".into(),
        sections: String::new(),
        profile: "mine".into(),
    };
    let there = answered(model, ConnectAwsAnswer::Planned(Ok(planned))).model;
    assert_eq!(there.screen, Screen::Home);
    assert_eq!(there.list.selected_row().unwrap().id.name, "mine");
}

#[test]
fn esc_goes_one_step_back_and_loses_nothing_typed() {
    let esc = |model| press(model, KeyCode::Esc);
    let pick = esc(fixtures::preview()).model;
    assert_eq!(dialog(&pick).step, Step::Pick);
    assert_eq!(dialog(&pick).picker.marked_count(), 2);
    let region = esc(esc(typed(pick, "prod")).model).model;
    assert_eq!(dialog(&region).step, Step::Region { refusal: None });
    assert_eq!(dialog(&region).region.as_str(), "us-east-1");
    let start = esc(region).model;
    assert_eq!(dialog(&start).start_url.as_str(), CLASSIC);
    let home = esc(start);
    assert_eq!(home.model.screen, Screen::Home);
    assert!(matches!(home.effects.as_slice(), [TuiEffect::LoadRows]));

    let stopped = esc(fixtures::reading());
    assert!(matches!(
        stopped.effects.as_slice(),
        [TuiEffect::StopRequest]
    ));
    // `q` is a letter of a name.
    assert_eq!(dialog(&typed(fixtures::pick(), "q")).step, Step::Pick);
}

/// `a` offers AWS first, with profiles there too, and comes back.
#[test]
fn aws_is_connected_again_from_the_palette() {
    let model = press(loaded(), KeyCode::Char('a')).model;
    let palette = model.palette.clone().unwrap();
    assert_eq!(palette.selected_item().unwrap().name, "connect aws");
    let model = press(typed(model, "aws"), KeyCode::Enter).model;
    assert!(matches!(dialog(&model).step, Step::StartUrl { .. }));
    let back = press(model, KeyCode::Esc).model;
    assert_eq!(back.palette.unwrap().input.as_str(), "connect aws");
}

#[test]
fn nothing_is_asked_while_a_console_opens() {
    let result = start_connecting_aws(opening_console());
    assert_eq!(result.model.screen, Screen::Home);
    assert!(result.model.notice.is_some());
}
