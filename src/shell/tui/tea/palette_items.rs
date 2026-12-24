//! What the command palette offers of the model: a place for each AWS profile
//! and row, and every action the tabs' keys start, as the key it is short for.
//! Choosing an action selects its row and presses that key, so it runs what
//! the key runs.

use crossterm::event::{KeyCode, KeyEvent};
use strum::VariantArray;

use super::add_provider::start_adding;
use super::messages::ProfileRow;
use super::palette::PaletteItem;
use super::provider_offers::offer_items;
use super::requests::leave_to;
use super::sources::Tab;
use super::update::{Handoff, TuiModel, UpdateResult, update_key};
use crate::domain::types::ProfileAuth;
use crate::domain::types::preset::Preset;
use crate::domain::types::request_history::HistoryEntry;

/// What choosing a candidate does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteTarget {
    Show(Place),
    Press {
        at: Place,
        key: KeyCode,
    },
    /// Enter on the profile, as it is while the readonly mode is on.
    AssumeReadonly(Place),
    /// Set the provider up in the dialog that adds one.
    Add(&'static Preset),
    /// Open the API explorer on this entry's form.
    Explore {
        api: String,
        entry: HistoryEntry,
    },
}

impl PaletteTarget {
    pub fn press(at: Place, key: KeyCode) -> Self {
        Self::Press { at, key }
    }

    /// Enter on the profile while the readonly mode is on.
    pub fn assume_readonly(profile: &str) -> Self {
        Self::AssumeReadonly(Place::Profile(profile.to_owned()))
    }

    fn place(&self) -> Option<&Place> {
        match self {
            Self::Show(place) | Self::Press { at: place, .. } | Self::AssumeReadonly(place) => {
                Some(place)
            }
            Self::Explore { .. } | Self::Add(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Tab(Tab),
    Profile(String),
    Row { tab: Tab, name: String },
}

/// The profiles, the tabs' rows and what their keys do. Every row has every
/// action of its tab: one it cannot do says why, as the key does, and leaves
/// the query to no other row. The selected rows come first, the one on screen
/// before those of the other tabs.
pub fn model_items(model: &TuiModel) -> Vec<PaletteItem> {
    let mut items: Vec<PaletteItem> = Vec::new();
    for profile in &model.profiles.all_profiles {
        items.extend(profile_items(profile, model.mode.readonly));
    }
    for &tab in Tab::VARIANTS {
        // What could be connected is offered once, below.
        let list = model.sources.list(tab);
        let list = list.filter(|list| !list.offers_providers());
        for row in list.map(|list| list.rows.as_slice()).unwrap_or_default() {
            let summary = row.summary();
            let place = Place::Row {
                tab,
                name: row.name.clone(),
            };
            // A login is asked for by name; everything else is only opened.
            if tab == Tab::Auth {
                let show = PaletteTarget::Show(place.clone());
                items.push(PaletteItem::new(row.kind, "", &row.name, &summary, show));
            }
            let press = PaletteTarget::press(place, KeyCode::Enter);
            let verb = tab.enter_verb();
            items.push(
                PaletteItem::new(row.kind, verb, &row.name, &summary, press).with_key("Enter"),
            );
        }
    }
    items.extend(screen_items(model));
    items.extend(offer_items());
    let selected = Tab::VARIANTS.iter().map(|tab| selected_place(model, *tab));
    let selected: Vec<Place> = selected.flatten().collect();
    for item in &mut items {
        item.of_selected_row = item
            .target
            .place()
            .is_some_and(|place| selected.contains(place));
    }
    let on_screen = selected_place(model, model.tab);
    items.sort_by_key(|item| {
        let is_on_screen = item.of_selected_row && item.target.place() == on_screen.as_ref();
        (!is_on_screen, !item.of_selected_row)
    });
    items
}

/// The row a tab has selected.
fn selected_place(model: &TuiModel, tab: Tab) -> Option<Place> {
    let Some(list) = model.sources.list(tab) else {
        return Some(Place::Profile(model.selected_profile()?.to_owned()));
    };
    let name = list.rows.get(list.selected)?.name.clone();
    Some(Place::Row { tab, name })
}

/// `readonly`: the mode is on, so Enter already asks for no more.
fn profile_items(row: &ProfileRow, readonly: bool) -> Vec<PaletteItem> {
    let name = &row.name;
    let place = Place::Profile(name.clone());
    let item = |verb, detail, key, target| {
        PaletteItem::new("aws", verb, name, detail, target).with_key(key)
    };
    let read_only = match row.auth {
        ProfileAuth::Role(_) => "credentials that can only read",
        _ => "refused: only a role kurama assumes can be narrowed",
    };
    let role = match &row.auth {
        ProfileAuth::Role(role_arn) | ProfileAuth::SdkRole(role_arn) => role_arn.clone(),
        ProfileAuth::Sso(sso) => sso.to_string(),
        ProfileAuth::IamUser => "credentials of its own".to_owned(),
    };
    vec![
        item("", &role, "", PaletteTarget::Show(place.clone())),
        item(
            "assume",
            if readonly {
                read_only
            } else {
                "credentials for this shell"
            },
            "Enter",
            PaletteTarget::press(place.clone(), KeyCode::Enter),
        ),
        item(
            "console",
            match row.auth {
                ProfileAuth::IamUser => "refused: this profile has no role_arn",
                _ => "the AWS console in the browser",
            },
            "o",
            PaletteTarget::press(place.clone(), KeyCode::Char('o')),
        ),
        item(
            "readonly",
            read_only,
            if readonly { "Enter" } else { "r Enter" },
            PaletteTarget::assume_readonly(name),
        ),
        item(
            "s3",
            "browse S3 as this profile",
            "s",
            PaletteTarget::press(place, KeyCode::Char('s')),
        ),
    ]
}

/// What the keys do that need no row.
fn screen_items(model: &TuiModel) -> Vec<PaletteItem> {
    let item = |name, detail, key, target| {
        PaletteItem::new("kurama", "", name, detail, target).with_key(key)
    };
    let on_aws = |key| PaletteTarget::press(Place::Tab(Tab::Aws), KeyCode::Char(key));
    let here = |key| PaletteTarget::press(Place::Tab(model.tab), KeyCode::Char(key));
    let switch = |on| {
        if on {
            "on: turn it off"
        } else {
            "off: turn it on"
        }
    };
    let mut items = vec![
        item(
            "readonly mode",
            switch(model.mode.readonly),
            "r",
            on_aws('r'),
        ),
        item(
            "auto-open console",
            switch(model.mode.console_launch),
            "c",
            on_aws('c'),
        ),
        item("search profiles", "filter the AWS tab", "/", on_aws('/')),
        item("help", "every key", "?", here('?')),
        item("quit", "leave kurama", "q", here('q')),
    ];
    for (&tab, key) in Tab::VARIANTS.iter().zip(["1", "2", "3", "4", "5", "6"]) {
        items.push(
            PaletteItem::new(
                "kurama",
                "tab",
                tab.label(),
                "switch to it",
                PaletteTarget::Show(Place::Tab(tab)),
            )
            .with_key(key),
        );
    }
    items
}

/// Do what the chosen candidate says; the palette is closed. A row that a
/// reload took away meanwhile has nothing done to it, nor to another.
pub fn run_target(mut model: TuiModel, target: PaletteTarget) -> UpdateResult {
    if let Some(gone) = target.place().and_then(|place| show(&mut model, place)) {
        model.notice = Some(format!("{gone} is not listed any more"));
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
        PaletteTarget::Explore { api, entry } => {
            model.tab = Tab::Api;
            let form = Handoff::Explore {
                api: api.clone(),
                entry: entry.clone(),
            };
            leave_to(model, PaletteTarget::Explore { api, entry }, form)
        }
    }
}

/// Select `place`, or name the row that is not there and change nothing.
pub(super) fn show(model: &mut TuiModel, place: &Place) -> Option<String> {
    match place {
        Place::Tab(tab) => model.tab = *tab,
        Place::Profile(name) => {
            let profiles = &mut model.profiles;
            let listed = profiles.all_profiles.iter();
            let Some(index) = listed.map(|row| &row.name).position(|row| row == name) else {
                return Some(name.clone());
            };
            profiles.filtered_profiles = profiles.all_profiles.clone();
            profiles.selected_index = index;
            model.tab = Tab::Aws;
            model.searching = false;
            model.search_query.clear();
        }
        Place::Row { tab, name } => {
            let list = model.sources.list_mut(*tab)?;
            let Some(index) = list.rows.iter().position(|row| row.name == *name) else {
                return Some(name.clone());
            };
            list.selected = index;
            model.tab = *tab;
        }
    }
    None
}

/// Whether `target` is what was done at `used`: that very action, or
/// anything at the place it only names.
pub fn is_use_of(target: &PaletteTarget, used: &PaletteTarget) -> bool {
    match (used, target) {
        (PaletteTarget::Show(used), PaletteTarget::Press { at, .. }) => used == at,
        _ => used == target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::tui::testing::fixtures::row;

    #[test]
    fn what_a_profile_is_refused_is_said_before_it_is_run() {
        let refused = |auth| {
            let row = ProfileRow {
                auth,
                ..row("dev", "-", false)
            };
            let items = profile_items(&row, false).into_iter();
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
