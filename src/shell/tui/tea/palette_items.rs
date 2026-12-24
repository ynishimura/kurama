//! What the command palette offers of the model: a place for each row, and
//! every action a key starts, as the key it is short for. Choosing an action
//! of a row selects the row and presses that key, so it runs what the key
//! runs; one that is for no row leaves the selected one as it is.

use crossterm::event::{KeyCode, KeyEvent};

use super::add_provider::start_adding;
use super::connect_aws::start_connecting_aws;
use super::connect_rows::{aws_item, claude_code_item, provider_items};
use super::home_list::Tab;
use super::list_keys::switch_mode;
use super::palette::PaletteItem;
use super::requests::leave_to;
use super::rows::{AwsProfile, Enter, HomeRow, Kind, RowId};
use super::update::{AppMode, Handoff, Mode, TuiModel, UpdateResult, update_key};
use crate::domain::types::ProfileAuth;
use crate::domain::types::preset::Preset;
use crate::domain::types::request_history::HistoryEntry;

/// The keys of the tabs.
const DIGITS: &str = "0123456789";

/// What choosing a candidate does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteTarget {
    Show(RowId),
    /// `at`: on this row, for a key that is for one.
    Press {
        at: Option<RowId>,
        key: KeyCode,
    },
    /// Enter on the profile, as it is while the readonly mode is on.
    AssumeReadonly(RowId),
    Switch(Mode),
    /// Connect the provider, or a second account of it.
    Connect(&'static Preset),
    /// Connect AWS, or more roles.
    ConnectAws,
    /// Open the API explorer on this entry's form.
    Explore {
        api: String,
        entry: HistoryEntry,
    },
}

impl PaletteTarget {
    pub fn press(at: RowId, key: KeyCode) -> Self {
        Self::Press { at: Some(at), key }
    }

    /// The row it is for.
    fn row(&self) -> Option<RowId> {
        match self {
            Self::Show(row) | Self::AssumeReadonly(row) => Some(row.clone()),
            Self::Press { at, .. } => at.clone(),
            Self::Explore { api, .. } => Some(RowId::new(Kind::Api, api)),
            Self::Switch(_) | Self::Connect(_) | Self::ConnectAws => None,
        }
    }
}

/// The rows and what their keys do. Every row has every action of its kind:
/// one it cannot do says why, as the key does, and leaves the query to no
/// other row. The selected one comes first.
pub fn model_items(model: &TuiModel) -> Vec<PaletteItem> {
    let selected = model.list.selected_row();
    let mut items: Vec<PaletteItem> = Vec::new();
    for row in &model.list.rows {
        let mut of_row = match &row.enter {
            Enter::Assume(profile) => profile_items(row, profile, model.mode.readonly),
            Enter::Run(_) | Enter::LogIn { .. } | Enter::Explain(_) => row_items(row),
            Enter::ConnectAws => vec![aws_item()],
            Enter::AddSkill => vec![claude_code_item(row)],
            // Every provider is offered below, one that is connected too.
            Enter::Connect(_) => Vec::new(),
        };
        for item in &mut of_row {
            item.of_selected_row = selected == Some(row);
        }
        items.append(&mut of_row);
    }
    items.extend(screen_items(model));
    if !(model.list.rows.iter()).any(|row| row.enter == Enter::ConnectAws) {
        items.push(aws_item());
    }
    items.extend(provider_items(selected));
    items.sort_by_key(|item| !item.of_selected_row);
    items
}

/// `connect <NAME>`
pub fn connect_item(name: &str, what: &str, target: PaletteTarget) -> PaletteItem {
    PaletteItem::new("kurama", "connect", name, what, target)
}

fn row_items(row: &HomeRow) -> Vec<PaletteItem> {
    let (id, summary) = (&row.id, row.summary());
    let item = |verb, target| PaletteItem::new(id.kind.column(), verb, &id.name, &summary, target);
    let press = PaletteTarget::press(id.clone(), KeyCode::Enter);
    let enter = item(id.kind.verb(), press).with_key("Enter");
    // A login is asked for by name; everything else is only opened.
    let show = (id.kind == Kind::Auth).then(|| item("", PaletteTarget::Show(id.clone())));
    show.into_iter().chain([enter]).collect()
}

/// `readonly`: the mode is on, so Enter already asks for no more.
fn profile_items(row: &HomeRow, profile: &AwsProfile, readonly: bool) -> Vec<PaletteItem> {
    let id = &row.id;
    let item = |verb, detail, key, target| {
        PaletteItem::new(id.kind.column(), verb, &id.name, detail, target).with_key(key)
    };
    let read_only = match profile.auth {
        ProfileAuth::Role(_) => "credentials that can only read",
        _ => "refused: only a role kurama assumes can be narrowed",
    };
    let role = match &profile.auth {
        ProfileAuth::Role(role_arn) | ProfileAuth::SdkRole(role_arn) => role_arn.clone(),
        ProfileAuth::Sso(sso) => sso.to_string(),
        ProfileAuth::IamUser => "credentials of its own".to_owned(),
    };
    vec![
        item("", &role, "", PaletteTarget::Show(id.clone())),
        item(
            "assume",
            match profile.auth {
                _ if readonly => read_only,
                ProfileAuth::IamUser => "its access keys, for this shell",
                _ => "credentials for this shell",
            },
            "Enter",
            PaletteTarget::press(id.clone(), KeyCode::Enter),
        ),
        item(
            "console",
            if profile.opens_the_console() {
                "the AWS console in the browser"
            } else {
                "refused: this profile has no role_arn"
            },
            "o",
            PaletteTarget::press(id.clone(), KeyCode::Char('o')),
        ),
        item(
            "readonly",
            read_only,
            if readonly { "Enter" } else { "r Enter" },
            PaletteTarget::AssumeReadonly(id.clone()),
        ),
        item(
            "s3",
            "browse S3 as this profile",
            "s",
            PaletteTarget::press(id.clone(), KeyCode::Char('s')),
        ),
    ]
}

/// What the keys do that are not for one row. The modes are for a profile:
/// with none there is nothing they change.
fn screen_items(model: &TuiModel) -> Vec<PaletteItem> {
    let item = |verb, name, detail, key: &'static str| {
        let press = PaletteTarget::Press {
            at: None,
            key: KeyCode::Char(key.as_bytes()[0].into()),
        };
        PaletteItem::new("kurama", verb, name, detail, press).with_key(key)
    };
    let switch = |on| {
        if on {
            "on: turn it off"
        } else {
            "off: turn it on"
        }
    };
    let mode_item = |name, is_on, key, mode| {
        let target = PaletteTarget::Switch(mode);
        PaletteItem::new("kurama", "", name, switch(is_on), target).with_key(key)
    };
    let AppMode {
        readonly,
        console_launch,
    } = model.mode;
    let mut items = Vec::new();
    if model.list.nearest_profile().is_some() {
        items.extend([
            mode_item("readonly mode", readonly, "r", Mode::Readonly),
            mode_item("auto-open console", console_launch, "c", Mode::AutoOpen),
        ]);
    }
    items.extend([
        item("", "search", "find a row by what it shows", "/"),
        item("", "help", "every key", "?"),
        item("", "quit", "leave kurama", "q"),
    ]);
    for (tab, key) in Tab::every().zip(0..) {
        items.push(item("tab", tab.label(), "switch to it", &DIGITS[key..=key]));
    }
    items
}

/// Do what the chosen candidate says; the palette is closed. A row that a
/// reload took away meanwhile has nothing done to it, nor to another.
pub fn run_target(mut model: TuiModel, target: PaletteTarget) -> UpdateResult {
    if let Some(row) = target.row()
        && !model.list.show(&row)
    {
        model.notice = Some(format!("{} is not listed any more", row.name));
        return UpdateResult::no_effect(model);
    }
    match target {
        PaletteTarget::Show(_) => UpdateResult::no_effect(model),
        PaletteTarget::Press { key, .. } => update_key(model, KeyEvent::from(key)),
        PaletteTarget::AssumeReadonly(_) => {
            let mode = std::mem::replace(&mut model.mode.readonly, true);
            let mut result = update_key(model, KeyEvent::from(KeyCode::Enter));
            result.model.mode.readonly = mode;
            result
        }
        PaletteTarget::Switch(mode) => switch_mode(model, mode),
        PaletteTarget::Connect(preset) => start_adding(model, preset),
        PaletteTarget::ConnectAws => start_connecting_aws(model),
        PaletteTarget::Explore { ref api, ref entry } => {
            let form = Handoff::Explore {
                api: api.clone(),
                entry: entry.clone(),
            };
            leave_to(model, target, form)
        }
    }
}

/// Whether `target` is what was done at `used`: that very action, or
/// anything at the place it only names.
pub fn is_use_of(target: &PaletteTarget, used: &PaletteTarget) -> bool {
    match (used, target) {
        (PaletteTarget::Show(used), PaletteTarget::Press { at, .. }) => Some(used) == at.as_ref(),
        _ => used == target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::fixtures::profile_row;

    #[test]
    fn what_a_profile_is_refused_is_said_before_it_is_run() {
        let refused = |auth| {
            let profile = AwsProfile {
                auth,
                session_expires_at: None,
            };
            let items = profile_items(&profile_row("dev"), &profile, false).into_iter();
            let refused = items.filter(|item| item.detail.starts_with("refused"));
            refused.map(|item| item.name).collect::<Vec<_>>()
        };
        let arn = || "arn:aws:iam::123456789012:role/Dev".to_owned();
        assert!(refused(ProfileAuth::Role(arn())).is_empty());
        assert_eq!(refused(ProfileAuth::SdkRole(arn())), ["readonly dev"]);
        assert_eq!(
            refused(ProfileAuth::Sso(Default::default())),
            ["readonly dev"]
        );
        assert_eq!(
            refused(ProfileAuth::IamUser),
            ["console dev", "readonly dev"]
        );
    }
}
