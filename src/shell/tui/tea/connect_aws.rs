//! The dialog that connects AWS: the start URL of the company's IAM Identity Center, its region where the URL does not say it, the sign-in, for which the screen is left, the roles to use, and the lines that go into ~/.aws/config. Pure: `aws_connector` reads and writes the file and asks IAM Identity Center.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::effects::TuiEffect;
use super::palette::Palette;
use super::requests::{leave, refuse_while_opening};
use super::role_picker::RolePicker;
use super::rows::{Kind, RowId};
use super::update::{Handoff, Screen, TuiModel, UpdateResult};
use crate::domain::functions::start_url::{StartUrl, parse_region, parse_start_url};
use crate::domain::types::SsoPortal;
use crate::domain::types::portal_role::{PortalAccount, PortalRole};
use crate::shell::tui::components::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

/// Below the question for the start URL. An indented line is something to type,
/// or looks like it.
pub const START_URL_HELP: &str = "\
It is the page where you choose an AWS account, and looks like
  https://<company>.awsapps.com/start
  https://<id>.portal.<region>.app.aws
The browser opens to sign in; then you choose your roles here.

With access keys instead, run this in another terminal:
  aws configure
and name the role to assume in ~/.aws/config:
  [profile dev]
  role_arn = arn:aws:iam::<account>:role/<role>
  source_profile = default
Then press Esc: the list is read again.";

/// Below the question for the region.
pub const REGION_HELP: &str = "\
This start URL does not say it. In the browser, open the start URL, choose an \
account and then \"Access keys\" beside a role: it is the \"SSO Region\" there. An \
administrator finds it in the settings of the IAM Identity Center console.";

const STOPPED: &str = "Stopped with Ctrl-C.";
const OTHER_REGION: &str = "If the browser showed an error, the region may be another one.";
const NO_ROLES: &str = "You can log in, but no AWS account is assigned to you. Ask an \
                        administrator of the IAM Identity Center, or log in as another user.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectAws {
    pub step: Step,
    pub start_url: LineInput,
    /// Empty where it was not asked for.
    pub region: LineInput,
    /// Where the login comes from.
    portal: Option<SsoPortal>,
    pub picker: RolePicker,
    /// The palette it was chosen in, open again after the last `Esc`.
    pub chosen_in: Option<Palette>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `refusal`: why the answer before was not taken.
    StartUrl {
        refusal: Option<String>,
        scroll: usize,
    },
    Region {
        refusal: Option<String>,
    },
    /// The screen is left for it.
    SigningIn,
    ReadingRoles,
    Pick,
    /// What the save would write, and the profile to stand on after it.
    Preview {
        lines: Vec<String>,
        scroll: usize,
        profile: String,
    },
    /// Nothing was written; why.
    Failed(String),
}

/// What the dialog asks of the runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectAwsEffect {
    FindPortal(StartUrl),
    ListAccounts(SsoPortal),
    ListRoles {
        portal: SsoPortal,
        accounts: Vec<PortalAccount>,
    },
    PlanProfiles {
        portal: SsoPortal,
        roles: Vec<PortalRole>,
    },
    /// Write what the last plan showed.
    SaveProfiles,
}

#[derive(Debug, Clone)]
pub enum ConnectAwsAnswer {
    /// `None`: a person has to say the region.
    Portal(Result<Option<SsoPortal>, String>),
    SignedIn,
    Accounts(Result<Vec<PortalAccount>, String>),
    /// And why there are none of an account, for each that was not read.
    Roles(Vec<PortalRole>, Vec<String>),
    Planned(Result<PlannedProfiles, String>),
    /// The profiles were written and the rows read again, or why not.
    Saved(Result<(), String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedProfiles {
    pub path: String,
    /// Empty where there is a profile for each role already.
    pub sections: String,
    /// The profile of the first role.
    pub profile: String,
}

impl Step {
    fn start_url() -> Self {
        Self::StartUrl {
            refusal: None,
            scroll: 0,
        }
    }

    fn is_question(&self) -> bool {
        matches!(self, Self::StartUrl { .. } | Self::Region { .. })
    }
}

impl ConnectAws {
    /// The question that was answered last.
    fn last_question(&self) -> Step {
        match self.region.is_empty() {
            true => Step::start_url(),
            false => Step::Region { refusal: None },
        }
    }

    /// Whether an input is open.
    pub fn takes_text(&self) -> bool {
        matches!(
            self.step,
            Step::StartUrl { .. } | Step::Region { .. } | Step::Pick
        )
    }

    /// Where Esc leads; `None` out of the dialog.
    fn step_before(&self) -> Option<Step> {
        match &self.step {
            Step::StartUrl { .. } => None,
            Step::Region { .. } => Some(Step::start_url()),
            Step::Preview { .. } | Step::Failed(_) if self.picker.count() > 1 => Some(Step::Pick),
            Step::SigningIn
            | Step::ReadingRoles
            | Step::Pick
            | Step::Preview { .. }
            | Step::Failed(_) => Some(self.last_question()),
        }
    }

    /// What Enter on a question leads to.
    fn check_answer(&mut self) -> Option<TuiEffect> {
        if matches!(self.step, Step::StartUrl { .. }) {
            // The one that was asked for is of the URL before.
            self.region = LineInput::default();
        }
        let parsed = parse_start_url(self.start_url.as_str());
        let answer = match &mut self.step {
            Step::StartUrl { refusal, .. } => parsed.map_err(|why| (refusal, why)),
            Step::Region { refusal } => parsed
                .and_then(|start| {
                    let region = Some(parse_region(self.region.as_str())?);
                    Ok(StartUrl { region, ..start })
                })
                .map_err(|why| (refusal, why)),
            _ => return None,
        };
        match answer {
            Ok(start) => Some(ConnectAwsEffect::FindPortal(start).into()),
            Err((refusal, why)) => {
                *refusal = Some(why);
                None
            }
        }
    }

    /// The start URL does not say the region.
    fn asks_region(&self) -> bool {
        parse_start_url(self.start_url.as_str()).is_ok_and(|start| start.region.is_none())
    }

    /// The sign-in the screen was left for gave no login: `why`, or it was
    /// stopped. The question comes back whose answer may be the reason: a wrong
    /// region is found out only by asking there.
    pub fn refuse_sign_in(&mut self, why: Option<String>) {
        let asks_region = self.asks_region();
        let refusal = Some(why.unwrap_or_else(|| match asks_region {
            true => format!("{STOPPED} {OTHER_REGION}"),
            false => STOPPED.into(),
        }));
        self.step = match &self.portal {
            Some(portal) if asks_region => {
                self.region = portal.region.as_str().into();
                Step::Region { refusal }
            }
            _ => Step::StartUrl { refusal, scroll: 0 },
        };
    }

    fn plan(&self) -> Option<TuiEffect> {
        let roles = self.picker.chosen();
        let portal = self.portal.clone().filter(|_| !roles.is_empty())?;
        Some(ConnectAwsEffect::PlanProfiles { portal, roles }.into())
    }

    fn read_next(&self) -> Option<TuiEffect> {
        let accounts = self.picker.next_batch().to_vec();
        let portal = self.portal.clone().filter(|_| !accounts.is_empty())?;
        Some(ConnectAwsEffect::ListRoles { portal, accounts }.into())
    }
}

impl From<ConnectAwsEffect> for TuiEffect {
    fn from(effect: ConnectAwsEffect) -> Self {
        Self::ConnectAws(effect)
    }
}

pub fn start_connecting_aws(mut model: TuiModel) -> UpdateResult {
    // It asks IAM Identity Center where the console is being asked for.
    if let Some(notice) = refuse_while_opening(&model) {
        model.notice = Some(notice);
        return UpdateResult::no_effect(model);
    }
    model.screen = Screen::ConnectAws(Box::new(ConnectAws {
        step: Step::start_url(),
        start_url: LineInput::default(),
        region: LineInput::default(),
        portal: None,
        picker: RolePicker::default(),
        chosen_in: None,
    }));
    UpdateResult::no_effect(model)
}

/// A key on the open dialog: `Esc`, and `q` where nothing is typed, goes one
/// step back, and out of the first.
pub fn update_connect_aws_key(mut model: TuiModel, key: KeyEvent) -> UpdateResult {
    let Screen::ConnectAws(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    if key.code == KeyCode::Esc || (key.code == KeyCode::Char('q') && !dialog.takes_text()) {
        return go_back(model);
    }
    let effect = match &mut dialog.step {
        Step::StartUrl { .. } | Step::Region { .. } if key.code == KeyCode::Enter => {
            dialog.check_answer()
        }
        Step::StartUrl { scroll, .. } if matches!(key.code, KeyCode::Up | KeyCode::Down) => {
            let last = START_URL_HELP.lines().count();
            *scroll = moved_selection(key.code, *scroll, last).unwrap_or(*scroll);
            None
        }
        Step::StartUrl { .. } => {
            dialog.start_url.handle_key(key);
            None
        }
        Step::Region { .. } => {
            dialog.region.handle_key(key);
            None
        }
        // The browser may have been signed in as somebody else.
        Step::Pick | Step::Preview { .. } if is_ctrl(key, 'r') => return sign_in(model, true),
        Step::Pick if key.code == KeyCode::Enter => dialog.plan(),
        Step::Pick => {
            dialog.picker.update_key(key);
            None
        }
        // Not Enter: the one that chose the roles may be held.
        Step::Preview { .. } if is_ctrl(key, 's') => Some(ConnectAwsEffect::SaveProfiles.into()),
        Step::Preview { lines, scroll, .. } => {
            *scroll = moved_selection(key.code, *scroll, lines.len()).unwrap_or(*scroll);
            None
        }
        Step::Failed(_) if key.code == KeyCode::Enter => {
            if dialog.picker.count() == 0 {
                // The login may be what is wrong, or the user it is of.
                return sign_in(model, true);
            }
            dialog.plan()
        }
        Step::Failed(_) | Step::SigningIn | Step::ReadingRoles => None,
    };
    with(model, effect)
}

fn is_ctrl(key: KeyEvent, letter: char) -> bool {
    (key.code, key.modifiers) == (KeyCode::Char(letter), KeyModifiers::CONTROL)
}

fn with(model: TuiModel, effect: Option<TuiEffect>) -> UpdateResult {
    UpdateResult::with_effects(model, effect.into_iter().collect())
}

fn go_back(mut model: TuiModel) -> UpdateResult {
    let Screen::ConnectAws(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    if dialog.step == Step::Pick && !dialog.picker.search.is_empty() {
        dialog.picker.clear_search();
        return UpdateResult::no_effect(model);
    }
    let effect = match dialog.step_before() {
        Some(step) => {
            let left = std::mem::replace(&mut dialog.step, step);
            (left == Step::ReadingRoles).then_some(TuiEffect::StopRequest)
        }
        None => {
            model.palette = dialog.chosen_in.take();
            model.screen = Screen::Home;
            // The access keys may be there by now.
            Some(TuiEffect::LoadRows)
        }
    };
    with(model, effect)
}

/// Leave the screen for the browser. `force`: a new login, whatever is there.
fn sign_in(mut model: TuiModel, force: bool) -> UpdateResult {
    let Screen::ConnectAws(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    let Some(portal) = dialog.portal.clone() else {
        return UpdateResult::no_effect(model);
    };
    dialog.step = Step::SigningIn;
    // They are of the login before.
    dialog.picker = RolePicker::default();
    leave(model, Handoff::ConnectAws { portal, force })
}

/// Go where the answer leads. One that comes after the dialog went elsewhere is
/// dropped.
pub fn update_connect_aws(mut model: TuiModel, answer: ConnectAwsAnswer) -> UpdateResult {
    let Screen::ConnectAws(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    let effect = match answer {
        ConnectAwsAnswer::Portal(Ok(Some(portal))) => {
            dialog.portal = Some(portal);
            return sign_in(model, false);
        }
        ConnectAwsAnswer::Portal(Ok(None)) => {
            dialog.step = Step::Region { refusal: None };
            None
        }
        ConnectAwsAnswer::Portal(Err(why)) => {
            dialog.step = Step::StartUrl {
                refusal: Some(why),
                scroll: 0,
            };
            None
        }
        ConnectAwsAnswer::SignedIn if dialog.step == Step::SigningIn => {
            dialog.step = Step::ReadingRoles;
            let portal = dialog.portal.clone();
            portal.map(|portal| ConnectAwsEffect::ListAccounts(portal).into())
        }
        ConnectAwsAnswer::Accounts(Ok(accounts)) if !accounts.is_empty() => {
            dialog.picker = RolePicker::of_accounts(accounts);
            dialog.read_next()
        }
        ConnectAwsAnswer::Accounts(answer) => {
            dialog.step = Step::Failed(answer.err().unwrap_or_else(|| NO_ROLES.into()));
            None
        }
        ConnectAwsAnswer::Roles(roles, failures) if !dialog.step.is_question() => {
            dialog.picker.add_batch(roles, failures);
            let next = dialog.read_next();
            if dialog.step != Step::ReadingRoles {
                next
            } else if dialog.picker.has_one_alone() {
                dialog.plan()
            } else {
                if dialog.picker.count() > 0 {
                    dialog.step = Step::Pick;
                } else if next.is_none() {
                    let failure = dialog.picker.failures.pop();
                    dialog.step = Step::Failed(failure.unwrap_or_else(|| NO_ROLES.into()));
                }
                next
            }
        }
        ConnectAwsAnswer::Planned(Ok(planned)) if planned.sections.is_empty() => {
            return stand_on(model, &planned.profile, "It is there already.");
        }
        ConnectAwsAnswer::Planned(Ok(planned)) => {
            let text = format!("Ctrl-S writes this to {}:\n\n", planned.path) + &planned.sections;
            dialog.step = Step::Preview {
                lines: text.lines().map(str::to_owned).collect(),
                scroll: 0,
                profile: planned.profile,
            };
            None
        }
        ConnectAwsAnswer::Planned(Err(why)) | ConnectAwsAnswer::Saved(Err(why)) => {
            dialog.step = Step::Failed(why);
            None
        }
        ConnectAwsAnswer::Saved(Ok(())) => {
            let Step::Preview { profile, .. } = &dialog.step else {
                return UpdateResult::no_effect(model);
            };
            let profile = profile.clone();
            return stand_on(model, &profile, "Saved.");
        }
        ConnectAwsAnswer::SignedIn | ConnectAwsAnswer::Roles(..) => None,
    };
    with(model, effect)
}

/// Back on the list, on the row of `profile`: its Enter is the first use.
fn stand_on(mut model: TuiModel, profile: &str, done: &str) -> UpdateResult {
    model.screen = Screen::Home;
    if model.list.show(&RowId::new(Kind::Aws, profile))
        && let Some(row) = model.list.selected_row()
    {
        model.notice = Some(format!("{done} {}", row.next));
    }
    UpdateResult::no_effect(model)
}

#[cfg(test)]
#[path = "connect_aws_tests.rs"]
mod tests;
