//! What the command palette offers of the model: a place for each row, and
//! every action a key starts, as the key it is short for. Choosing an action
//! selects its row and presses that key, so it runs what the key runs.

use crossterm::event::{KeyCode, KeyEvent};

use super::add_provider::start_adding;
use super::connect_rows::add_items;
use super::home_list::Tab;
use super::palette::PaletteItem;
use super::requests::leave_to;
use super::rows::{AwsProfile, HomeRow, Kind, RowId};
use super::update::{Handoff, TuiModel, UpdateResult, update_key};
use crate::domain::types::ProfileAuth;
use crate::domain::types::preset::Preset;
use crate::domain::types::request_history::HistoryEntry;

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
    /// Set the provider up in the dialog that adds one.
    Add(&'static Preset),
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
            Self::Add(_) => None,
        }
    }
}

/// The rows and what their keys do. Every row has every action of its kind:
/// one it cannot do says why, as the key does, and leaves the query to no
/// other row. The selected one comes first.
pub fn model_items(model: &TuiModel) -> Vec<PaletteItem> {
    let selected = model.list.selected_row();
    let mut items: Vec<PaletteItem> = Vec::new();
    // What could be connected is offered once, below.
    for row in model.list.rows.iter().filter(|row| !row.connects()) {
        let mut of_row = match row.aws_profile() {
            Some(profile) => profile_items(row, profile, model.mode.readonly),
            None => row_items(row),
        };
        for item in &mut of_row {
            item.of_selected_row = selected == Some(row);
        }
        items.append(&mut of_row);
    }
    items.extend(screen_items(model));
    items.extend(add_items());
    items.sort_by_key(|item| !item.of_selected_row);
    items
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
            if readonly {
                read_only
            } else {
                "credentials for this shell"
            },
            "Enter",
            PaletteTarget::press(id.clone(), KeyCode::Enter),
        ),
        item(
            "console",
            match profile.auth {
                ProfileAuth::IamUser => "refused: this profile has no role_arn",
                _ => "the AWS console in the browser",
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

/// What the keys do that are not for one row. The modes are toggled on a
/// profile: with none there is nothing they change.
fn screen_items(model: &TuiModel) -> Vec<PaletteItem> {
    let item = |at: Option<&HomeRow>, verb, name, detail, key: &'static str| {
        let press = PaletteTarget::Press {
            at: at.map(|row| row.id.clone()),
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
    let mode = &model.mode;
    let mut items = Vec::new();
    if let profile @ Some(_) = model.list.nearest_profile() {
        items.extend([
            item(profile, "", "readonly mode", switch(mode.readonly), "r"),
            item(
                profile,
                "",
                "auto-open console",
                switch(mode.console_launch),
                "c",
            ),
        ]);
    }
    items.extend([
        item(None, "", "search", "find a row by its name", "/"),
        item(None, "", "help", "every key", "?"),
        item(None, "", "quit", "leave kurama", "q"),
    ]);
    for (tab, key) in Tab::every().zip(["0", "1", "2", "3", "4", "5", "6"]) {
        items.push(item(None, "tab", tab.label(), "switch to it", key));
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
        PaletteTarget::Add(preset) => start_adding(model, preset),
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
