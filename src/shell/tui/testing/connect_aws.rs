//! Every step of the dialog that connects AWS, reached as a person reaches it: by its keys, with what the runtime answers.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::fixtures::nothing_configured;
use crate::domain::types::SsoPortal;
use crate::domain::types::portal_role::{PortalAccount, PortalRole};
use crate::shell::tui::tea::connect_aws::{ConnectAwsAnswer, PlannedProfiles};
use crate::shell::tui::tea::messages::TuiMessage;
use crate::shell::tui::tea::update::{Screen, TuiModel, UpdateResult, tea_update};

pub const CLASSIC: &str = "https://corp.awsapps.com/start";

pub fn portal() -> SsoPortal {
    SsoPortal {
        start_url: CLASSIC.into(),
        region: "us-east-1".into(),
        session: Some("corp".into()),
        scopes: vec![SsoPortal::ACCOUNT_ACCESS.into()],
    }
}

pub fn accounts(names: &[&str]) -> Vec<PortalAccount> {
    let account = |(number, name): (u64, &&str)| PortalAccount {
        id: format!("{:012}", 111122223333 * number),
        name: name.to_string(),
    };
    (1..).zip(names).map(account).collect()
}

/// `Admin` and `Reader` in each.
pub fn roles(accounts: &[PortalAccount]) -> Vec<PortalRole> {
    let of = |account: &PortalAccount| {
        ["Admin", "Reader"].map(|name| PortalRole {
            account: account.clone(),
            name: name.into(),
        })
    };
    accounts.iter().flat_map(of).collect()
}

pub fn answered(model: TuiModel, answer: ConnectAwsAnswer) -> UpdateResult {
    tea_update(model, TuiMessage::ConnectAws(answer))
}

fn tell(model: TuiModel, answer: ConnectAwsAnswer) -> TuiModel {
    answered(model, answer).model
}

pub fn press(model: TuiModel, key: impl Into<KeyEvent>) -> UpdateResult {
    tea_update(model, TuiMessage::Key(key.into()))
}

pub fn ctrl(letter: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL)
}

pub fn typed(model: TuiModel, text: &str) -> TuiModel {
    let letters = text.chars().map(KeyCode::Char);
    letters.fold(model, |model, letter| press(model, letter).model)
}

/// Enter on the first row a new user sees.
pub fn start_url() -> TuiModel {
    press(nothing_configured(), KeyCode::Enter).model
}

pub fn start_url_refused() -> TuiModel {
    let model = typed(start_url(), "https://corp.example.com/start");
    press(model, KeyCode::Enter).model
}

pub fn region() -> TuiModel {
    let model = press(typed(start_url(), CLASSIC), KeyCode::Enter).model;
    tell(model, ConnectAwsAnswer::Portal(Ok(None)))
}

pub fn signing_in() -> TuiModel {
    let model = press(typed(region(), "us-east-1"), KeyCode::Enter).model;
    let mut model = tell(model, ConnectAwsAnswer::Portal(Ok(Some(portal()))));
    // The runtime took it.
    model.handoff = None;
    model.should_exit = false;
    model
}

pub fn region_refused() -> TuiModel {
    let mut model = signing_in();
    if let Screen::ConnectAws(dialog) = &mut model.screen {
        dialog.refuse_sign_in(Some(format!(
            "IAM Identity Center ({CLASSIC}, us-east-1) gave no login: Invalid request"
        )));
    }
    model
}

pub fn reading() -> TuiModel {
    tell(signing_in(), ConnectAwsAnswer::SignedIn)
}

/// The roles of the first accounts, two of them marked.
pub fn pick() -> TuiModel {
    let accounts = accounts(&[
        "Data platform",
        "Production (EU)",
        "Sandbox",
        "Security",
        "Shared services with a name that is far too long for a column of any terminal here, on and on",
        "Staging",
        "Website",
    ]);
    let roles = roles(&accounts[..5]);
    let model = tell(reading(), ConnectAwsAnswer::Accounts(Ok(accounts)));
    let model = tell(model, ConnectAwsAnswer::Roles(roles, vec![]));
    let keys = [KeyCode::Tab, KeyCode::Down, KeyCode::Down, KeyCode::Tab];
    keys.into_iter()
        .fold(model, |model, key| press(model, key).model)
}

pub fn search() -> TuiModel {
    let ended = ["Staging", "Website"].map(|account| {
        format!(
            "IAM Identity Center did not list the roles of {account}: Session token not found or \
             invalid"
        )
    });
    let model = tell(pick(), ConnectAwsAnswer::Roles(vec![], ended.into()));
    typed(model, "eu read")
}

pub fn preview() -> TuiModel {
    let sections = "\
[sso-session corp]
sso_start_url = https://corp.awsapps.com/start
sso_region = us-east-1
sso_registration_scopes = sso:account:access

[profile data-platform-admin]
sso_session = corp
sso_account_id = 111122223333
sso_role_name = Admin
region = us-east-1

[profile production-eu-admin]
sso_session = corp
sso_account_id = 222244446666
sso_role_name = Admin
region = us-east-1
";
    let planned = PlannedProfiles {
        path: "/home/me/.aws/config".into(),
        sections: sections.into(),
        profile: "data-platform-admin".into(),
    };
    tell(pick(), ConnectAwsAnswer::Planned(Ok(planned)))
}

pub fn failed() -> TuiModel {
    let why = "CONFIG_WRITE_FAILED: /home/me/.aws/config changed after kurama read it; nothing \
               was written\nhint: /home/me/.aws/config was changed by something else after kurama \
               read it; try again to start from the current file";
    tell(preview(), ConnectAwsAnswer::Saved(Err(why.into())))
}

pub fn all() -> Vec<(&'static str, TuiModel)> {
    vec![
        ("connect_aws_start_url", start_url()),
        ("connect_aws_start_url_refused", start_url_refused()),
        ("connect_aws_region", region()),
        ("connect_aws_region_refused", region_refused()),
        ("connect_aws_signing_in", signing_in()),
        ("connect_aws_reading", reading()),
        ("connect_aws_pick", pick()),
        ("connect_aws_search", search()),
        ("connect_aws_preview", preview()),
        ("connect_aws_failed", failed()),
    ]
}
