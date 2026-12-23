//! What the command palette offers of the model: a place for each AWS profile
//! and row, and every action the tabs' keys start, as the key it is short for.
//! Choosing an action selects its row and presses that key, so it runs what
//! the key runs.

use crossterm::event::{KeyCode, KeyEvent};
use strum::VariantArray;

use super::palette::PaletteItem;
use super::requests::leave_to;
use super::sources::{Enter, Tab};
use super::update::{Handoff, TuiModel, UpdateResult, update_key};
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
            Self::Explore { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Tab(Tab),
    Profile(String),
    Row { tab: Tab, name: String },
}

/// The profiles, the tabs' rows and what their keys do: the row the screen has
/// selected first, so that `console` alone means its console.
pub fn model_items(model: &TuiModel) -> Vec<PaletteItem> {
    let mut items: Vec<PaletteItem> = Vec::new();
    for profile in &model.profiles.all_profiles {
        items.extend(profile_items(&profile.name, profile.role_arn.as_deref()));
    }
    for &tab in Tab::VARIANTS {
        let rows = model.sources.list(tab).map(|list| list.rows.as_slice());
        for row in rows.unwrap_or_default() {
            let summary = row.summary();
            let place = Place::Row {
                tab,
                name: row.name.clone(),
            };
            let runs = matches!(row.enter, Enter::Run(_));
            // A row that only opens is opened; a login is asked for by name.
            if !runs || tab == Tab::Auth {
                let show = PaletteTarget::Show(place.clone());
                items.push(PaletteItem::new(row.kind, "", &row.name, &summary, show));
            }
            if runs {
                let press = PaletteTarget::press(place, KeyCode::Enter);
                let verb = tab.enter_verb();
                items.push(
                    PaletteItem::new(row.kind, verb, &row.name, &summary, press).with_key("Enter"),
                );
            }
        }
    }
    items.extend(screen_items(model));
    if let Some(selected) = selected_place(model) {
        items.sort_by_key(|item| item.target.place() != Some(&selected));
    }
    items
}

fn selected_place(model: &TuiModel) -> Option<Place> {
    let Some(list) = model.sources.list(model.tab) else {
        return Some(Place::Profile(model.selected_profile()?.to_owned()));
    };
    let name = list.rows.get(list.selected)?.name.clone();
    Some(Place::Row {
        tab: model.tab,
        name,
    })
}

fn profile_items(name: &str, role_arn: Option<&str>) -> Vec<PaletteItem> {
    let place = Place::Profile(name.to_owned());
    let item = |verb, detail, key, target| {
        PaletteItem::new("aws", verb, name, detail, target).with_key(key)
    };
    let mut items = vec![
        item(
            "",
            role_arn.unwrap_or("credentials of its own"),
            "",
            PaletteTarget::Show(place.clone()),
        ),
        item(
            "assume",
            "credentials for this shell",
            "Enter",
            PaletteTarget::press(place.clone(), KeyCode::Enter),
        ),
    ];
    if role_arn.is_some() {
        items.push(item(
            "console",
            "the AWS console in the browser",
            "o",
            PaletteTarget::press(place.clone(), KeyCode::Char('o')),
        ));
        items.push(item(
            "readonly",
            "credentials that can only read",
            "r Enter",
            PaletteTarget::assume_readonly(name),
        ));
    }
    items.push(item(
        "s3",
        "browse S3 as this profile",
        "s",
        PaletteTarget::press(place, KeyCode::Char('s')),
    ));
    items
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

/// Do what the chosen candidate says; the palette is closed.
pub fn run_target(mut model: TuiModel, target: PaletteTarget) -> UpdateResult {
    match target {
        PaletteTarget::Show(place) => {
            show(&mut model, place);
            UpdateResult::no_effect(model)
        }
        PaletteTarget::Press { at, key } => {
            show(&mut model, at);
            update_key(model, KeyEvent::from(key))
        }
        PaletteTarget::AssumeReadonly(profile) => {
            show(&mut model, profile);
            let mode = std::mem::replace(&mut model.mode.readonly, true);
            let mut result = update_key(model, KeyEvent::from(KeyCode::Enter));
            result.model.mode.readonly = mode;
            result
        }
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

fn show(model: &mut TuiModel, place: Place) {
    match place {
        Place::Tab(tab) => model.tab = tab,
        Place::Profile(name) => {
            model.tab = Tab::Aws;
            model.searching = false;
            model.search_query.clear();
            model.profiles.filtered_profiles = model.profiles.all_profiles.clone();
            model.profiles.selected_index = model
                .profiles
                .filtered_profiles
                .iter()
                .position(|row| row.name == name)
                .unwrap_or(0);
        }
        Place::Row { tab, name } => {
            model.tab = tab;
            if let Some(list) = model.sources.list_mut(tab)
                && let Some(index) = list.rows.iter().position(|row| row.name == name)
            {
                list.selected = index;
            }
        }
    }
}

/// Whether `target` is what was done at `used`: that very action, or
/// anything at the place it only names.
pub fn is_use_of(target: &PaletteTarget, used: &PaletteTarget) -> bool {
    match (used, target) {
        (PaletteTarget::Show(used), PaletteTarget::Press { at, .. }) => used == at,
        _ => used == target,
    }
}
