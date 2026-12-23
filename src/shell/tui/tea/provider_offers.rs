//! The providers `kurama preset` can set up, as the home screen offers them:
//! rows of an Auth or API tab with nothing of its own, and `add <PRESET>` in
//! the palette. Every preset of the catalog is offered. Pure.

use super::palette::{Palette, PaletteItem, PaletteScope};
use super::palette_items::PaletteTarget;
use super::sources::{Enter, SourceList, SourceRow};
use super::update::{TuiModel, UpdateResult};
use crate::domain::functions::preset_render::input_keys;
use crate::domain::types::preset::{PRESETS, Preset};

/// What Enter does to an offered provider, in the key hints.
pub const OFFER_VERB: &str = "set up";

/// The rows of a tab of `kind` that has none of its own.
pub fn offer_rows(kind: &'static str) -> Vec<SourceRow> {
    PRESETS.iter().map(|preset| offer(kind, preset)).collect()
}

fn offer(kind: &'static str, preset: &'static Preset) -> SourceRow {
    SourceRow {
        name: preset.id.to_owned(),
        kind,
        state: preset.title.to_owned(),
        active: false,
        details: vec![
            ("Provider", preset.title.to_owned()),
            ("Signs in by", preset.auth.kind.summary()),
            ("Base URL", preset.api.base_url.to_owned()),
            ("Asks for", input_keys(preset).join(", ")),
            ("Page", preset.docs_url.to_owned()),
        ],
        next: "Enter sets it up".to_owned(),
        enter: Enter::Add(preset),
    }
}

impl SourceList {
    /// Whether the rows are what could be connected, not what is.
    pub fn offers_providers(&self) -> bool {
        let first = self.rows.first();
        first.is_some_and(|row| matches!(row.enter, Enter::Add(_)))
    }
}

/// `add <PRESET>` for each provider.
pub fn offer_items() -> impl Iterator<Item = PaletteItem> {
    PRESETS.iter().map(|preset| {
        let add = PaletteTarget::Add(preset);
        PaletteItem::new("kurama", "add", preset.id, preset.title, add)
    })
}

/// `a`: choose a provider in the palette, which then lists nothing else.
pub fn choose_provider(mut model: TuiModel) -> UpdateResult {
    let items = offer_items().collect();
    model.palette = Some(Palette::new(PaletteScope::Providers, items, Vec::new()));
    UpdateResult::no_effect(model)
}
