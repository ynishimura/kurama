//! TEA update function - Pure state transitions
//!
//! The update function is the core of TEA architecture.
//! It takes the current state and a message, and returns the new state
//! along with any effects that need to be executed.
//!
//! This function is completely pure - no I/O, no side effects.

use super::add_provider::{
    AddProvider, Step, update_add_provider_key, update_key_tried, update_provider_planned,
    update_provider_saved,
};
use super::effects::TuiEffect;
use super::messages::{CodeAsked, ProfileRow, ProfilesLoadedResult, TuiMessage};
use super::palette::{Palette, PaletteFiles, update_palette_key};
use super::palette_items::{PaletteTarget, model_items};
use super::requests::{
    Assuming, Opening, browse_s3, request_role, start_profile_action, stop_request,
    update_assume_role_completed, update_browser_opened, update_console_url_generated,
};
use super::sources::{Sources, Tab, update_source_key};
use crate::domain::types::Timestamp;
use crate::domain::types::request_history::HistoryEntry;
use crate::shell::tui::clicks::ClickTarget;
use crate::shell::tui::components::list_navigation::moved_selection;
use crate::shell::tui::components::{LineInput, closes_box, opens_help};
use crossterm::event::{KeyCode, KeyModifiers};
use strum::VariantArray;

/// Length of a TOTP code.
pub const MFA_CODE_LEN: usize = 6;

/// TUI Model - Application state
#[derive(Debug, Clone)]
pub struct TuiModel {
    /// Current screen/view state
    pub screen: Screen,
    /// Profile data
    pub profiles: ProfileListModel,
    /// MFA input state
    pub mfa_input: MfaInputModel,
    /// Application mode settings
    pub mode: AppMode,
    /// Current profile search query.
    pub search_query: LineInput,
    /// Whether profile-list keys edit the search query.
    pub searching: bool,
    /// Whether the app should exit
    pub should_exit: bool,
    /// The clock as of the last tick, for the time a session has left.
    pub now: Timestamp,
    /// The tab on screen.
    pub tab: Tab,
    /// The rows of every tab but AWS.
    pub sources: Sources,
    /// One line in the header until the next key.
    pub notice: Option<String>,
    /// What to run once the screen is left, before it opens again.
    pub handoff: Option<Handoff>,
    /// The command palette, while it is open.
    pub palette: Option<Palette>,
    /// What the runtime read for the palette; `None` until it is first opened.
    pub palette_files: Option<PaletteFiles>,
    /// What was started since kurama is open, newest first.
    pub used: Vec<PaletteTarget>,
    /// The console being opened beside the list.
    pub opening: Option<Opening>,
    /// What the console that was opening ended in, until the list is back:
    /// it must not take the keys typed into a search.
    pub next_screen: Option<Screen>,
}

/// A command the home screen leaves to, and opens again after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handoff {
    /// `kurama <args>` (`login`, the API or database explorer).
    Run(Vec<String>),
    /// `kurama api <API>` with the form of `entry` open.
    Explore { api: String, entry: HistoryEntry },
}

/// Current screen being displayed
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    ProfileList,
    MfaInput,
    Assuming(Assuming),
    Success(SuccessModel),
    Error(ErrorModel),
    Help,
    /// What to know of a row Enter has nothing to run for, until it is closed.
    Explanation(String),
    AddProvider(AddProvider),
}

/// Profile list model
#[derive(Debug, Clone, Default)]
pub struct ProfileListModel {
    /// All available profiles, sorted by name
    pub all_profiles: Vec<ProfileRow>,
    /// Filtered profiles (based on search)
    pub filtered_profiles: Vec<ProfileRow>,
    /// Currently selected index
    pub selected_index: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    /// Loading state
    pub loading: bool,
}

/// MFA input model
#[derive(Clone, Default)]
pub struct MfaInputModel {
    /// Resume a browser-only launch when this prompt is submitted.
    pub console_only: bool,
    /// Resume it with the permissions it was asked for with.
    pub readonly: bool,
    pub why: CodeAsked,
    /// Current MFA input value
    pub value: String,
    /// MFA serial number
    pub serial: String,
    /// Profile name requiring MFA
    pub profile: String,
}

impl std::fmt::Debug for MfaInputModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MfaInputModel")
            .field("value", &(!self.value.is_empty()).then_some("[REDACTED]"))
            .field("console_only", &self.console_only)
            .field("readonly", &self.readonly)
            .field("why", &self.why)
            .field("serial", &self.serial)
            .field("profile", &self.profile)
            .finish()
    }
}

/// Success model
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuccessModel {
    pub profile: String,
    pub access_key_id: String,
}

/// Error model
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorModel {
    pub message: String,
    /// The browser did not open the console: the screen names the command
    /// that prints its URL, which is never printed here.
    pub console_fallback: Option<ConsoleFallback>,
}

/// What a console launch whose browser did not open leaves the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsoleFallback {
    /// The permissions of the launch that failed.
    pub readonly: bool,
    /// Enter with auto-open: the shell still gets the credentials.
    pub exported: bool,
}

/// Application mode settings
#[derive(Debug, Clone, Default)]
pub struct AppMode {
    pub readonly: bool,
    pub console_launch: bool,
}

impl TuiModel {
    /// Create a new TUI model with initial state
    pub fn new(readonly: bool, console_launch: bool) -> Self {
        Self {
            screen: Screen::ProfileList,
            profiles: ProfileListModel {
                loading: true,
                ..Default::default()
            },
            mfa_input: MfaInputModel::default(),
            mode: AppMode {
                readonly,
                console_launch,
            },
            search_query: LineInput::default(),
            searching: false,
            should_exit: false,
            now: Timestamp::UNIX_EPOCH,
            tab: Tab::Aws,
            sources: Sources::default(),
            notice: None,
            handoff: None,
            palette: None,
            palette_files: None,
            used: Vec::new(),
            opening: None,
            next_screen: None,
        }
    }

    /// Whether an input is open.
    pub fn takes_text(&self) -> bool {
        match &self.screen {
            _ if self.palette.is_some() => true,
            Screen::ProfileList => self.searching,
            Screen::MfaInput => true,
            Screen::AddProvider(dialog) => matches!(dialog.step, Step::Ask(_)),
            Screen::Assuming(_)
            | Screen::Success(_)
            | Screen::Error(_)
            | Screen::Help
            | Screen::Explanation(_) => false,
        }
    }

    /// The list, with nothing being typed into it.
    fn shows_the_list(&self) -> bool {
        self.screen == Screen::ProfileList && !self.searching && self.palette.is_none()
    }

    /// Put `action` first among what the palette offers without a query.
    pub fn remember(&mut self, action: PaletteTarget) {
        self.used.retain(|used| *used != action);
        self.used.insert(0, action);
    }

    pub fn selected_row(&self) -> Option<&ProfileRow> {
        self.profiles
            .filtered_profiles
            .get(self.profiles.selected_index)
    }

    /// Get the currently selected profile name
    pub fn selected_profile(&self) -> Option<&str> {
        self.selected_row().map(|row| row.name.as_str())
    }
}

/// Update result containing new model and effects
pub struct UpdateResult {
    pub model: TuiModel,
    pub effects: Vec<TuiEffect>,
}

impl UpdateResult {
    /// Create a result with no effects
    pub fn no_effect(model: TuiModel) -> Self {
        Self {
            model,
            effects: vec![],
        }
    }

    /// Create a result with effects
    pub fn with_effects(model: TuiModel, effects: Vec<TuiEffect>) -> Self {
        Self { model, effects }
    }

    /// Create a result with a single effect
    pub fn with_effect(model: TuiModel, effect: TuiEffect) -> Self {
        Self {
            model,
            effects: vec![effect],
        }
    }
}

/// Pure update function - the heart of TEA
///
/// This function takes the current model and a message, and returns
/// a new model along with any effects that need to be executed.
///
/// # Purity
/// This function is completely pure:
/// - No I/O operations
/// - No side effects
/// - Deterministic output for the same inputs
pub fn tea_update(model: TuiModel, msg: TuiMessage) -> UpdateResult {
    let mut result = apply(model, msg);
    let model = &mut result.model;
    let is_free = model.shows_the_list() || matches!(model.screen, Screen::Assuming(_));
    if let Some(screen) = model.next_screen.take_if(|_| is_free) {
        model.screen = screen;
    }
    // See `layout::first_shown`.
    let profiles = &mut model.profiles;
    profiles.first = profiles.first.min(profiles.selected_index);
    if let Some(list) = model.sources.list_mut(model.tab) {
        list.first = list.first.min(list.selected);
    }
    if let Some(palette) = &mut model.palette {
        palette.first = palette.first.min(palette.selected);
    }
    result
}

fn apply(model: TuiModel, msg: TuiMessage) -> UpdateResult {
    match msg {
        TuiMessage::Key(key) => update_key(model, key),
        TuiMessage::Clicked(ClickTarget::Wheel { arrow, .. }) => update_key(model, arrow.into()),
        TuiMessage::Clicked(target) => {
            let mut model = model;
            update_click(&mut model, target);
            UpdateResult::no_effect(model)
        }
        TuiMessage::Resize => UpdateResult::no_effect(model),
        TuiMessage::Tick(now) => {
            let mut model = model;
            model.now = now;
            UpdateResult::no_effect(model)
        }
        TuiMessage::ProfilesLoaded(result) => update_profiles_loaded(model, result),
        TuiMessage::AssumeRoleCompleted(result) => update_assume_role_completed(model, result),
        TuiMessage::ConsoleUrlGenerated(result) => update_console_url_generated(model, result),
        TuiMessage::BrowserOpened(result) => update_browser_opened(model, result),
        TuiMessage::SourcesLoaded(mut sources) => {
            let mut model = model;
            sources.keep_selection_from(&model.sources);
            model.sources = sources;
            // Without a profile the AWS tab has nothing to press Enter on.
            if model.tab == Tab::Aws
                && model.screen == Screen::ProfileList
                && model.profiles.all_profiles.is_empty()
                && let Some(tab) = model.sources.first_with_rows()
            {
                model.tab = tab;
            }
            UpdateResult::no_effect(model)
        }
        TuiMessage::PaletteFilesRead(files) => {
            let mut model = model;
            if let Some(palette) = &mut model.palette {
                palette.add(files.clone());
            }
            model.palette_files = Some(files);
            UpdateResult::no_effect(model)
        }
        TuiMessage::ProviderPlanned(planned) => update_provider_planned(model, planned),
        TuiMessage::KeyTried(tried) => update_key_tried(model, tried),
        TuiMessage::ProviderSaved(saved) => update_provider_saved(model, saved),
    }
}

/// Handle quit message
fn update_quit(mut model: TuiModel) -> UpdateResult {
    model.should_exit = true;
    UpdateResult::with_effect(model, TuiEffect::Exit)
}

/// Handle key events based on current screen
pub fn update_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    model.notice = None;
    if (key.code, key.modifiers) == (KeyCode::Char('c'), KeyModifiers::CONTROL) {
        return update_quit(model);
    }
    if model.palette.is_some() {
        return update_palette_key(model, key);
    }
    let palette_key = matches!(
        (key.code, key.modifiers),
        (KeyCode::Char('k'), KeyModifiers::CONTROL) | (KeyCode::Char(':'), _)
    );
    if palette_key && model.screen == Screen::ProfileList && !model.searching {
        return open_palette(model, "");
    }
    let q_quits = match model.screen {
        Screen::ProfileList => !model.searching,
        Screen::Help | Screen::Error(_) | Screen::Explanation(_) | Screen::AddProvider(_) => false,
        Screen::MfaInput | Screen::Assuming(_) | Screen::Success(_) => true,
    };
    if q_quits && (key.code, key.modifiers) == (KeyCode::Char('q'), KeyModifiers::NONE) {
        return update_quit(model);
    }

    if model.screen == Screen::ProfileList && !model.searching {
        if key.code == KeyCode::Esc && model.opening.is_some() {
            return stop_request(model);
        }
        if let Some(tab) = model.tab.for_key(key.code) {
            model.tab = tab;
            return UpdateResult::no_effect(model);
        }
        if model.tab != Tab::Aws {
            return update_source_key(model, key);
        }
    }
    match model.screen {
        Screen::ProfileList => update_profile_list_key(model, key),
        Screen::MfaInput => update_mfa_input_key(model, key),
        Screen::Help | Screen::Error(_) | Screen::Explanation(_) => update_box_key(model, key),
        Screen::Success(_) => update_success_key(model, key),
        Screen::Assuming(_) if key.code == KeyCode::Esc => stop_request(model),
        Screen::Assuming(_) => UpdateResult::no_effect(model),
        Screen::AddProvider(_) => update_add_provider_key(model, key),
    }
}

/// Select what was clicked: a row of the palette while it is open, else a
/// tab or a row of its list. A search being typed is kept as its filter.
fn update_click(model: &mut TuiModel, target: ClickTarget) {
    model.notice = None;
    model.searching = false;
    match target {
        ClickTarget::Tab(index) => model.tab = Tab::VARIANTS[index],
        ClickTarget::Row { row, first } => {
            if let Some(palette) = &mut model.palette {
                (palette.selected, palette.first) = (row, first);
                return;
            }
            match model.sources.list_mut(model.tab) {
                Some(list) => (list.selected, list.first) = (row, first),
                None => (model.profiles.selected_index, model.profiles.first) = (row, first),
            }
        }
        ClickTarget::Cell { .. } | ClickTarget::Wheel { .. } => {}
    }
}

/// Open the palette on what the model holds, with `query` typed; the files are
/// read once, the first time.
pub(super) fn open_palette(mut model: TuiModel, query: &str) -> UpdateResult {
    let mut palette = Palette::new(model_items(&model), query, model.used.clone());
    let read = model.palette_files.clone();
    let effect = read.is_none().then_some(TuiEffect::ReadPaletteFiles);
    palette.add(read.unwrap_or_default());
    model.palette = Some(palette);
    UpdateResult {
        model,
        effects: effect.into_iter().collect(),
    }
}

/// Handle key events in profile list screen
fn update_profile_list_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    if model.searching {
        return update_search_key(model, key);
    }

    let total = model.profiles.filtered_profiles.len();

    match key.code {
        // Navigation
        code if let Some(index) = moved_selection(code, model.profiles.selected_index, total) => {
            model.profiles.selected_index = index;
            UpdateResult::no_effect(model)
        }

        // Selection
        KeyCode::Enter => start_profile_action(model, false),
        KeyCode::Char('o') if key.modifiers == KeyModifiers::NONE => {
            start_profile_action(model, true)
        }
        KeyCode::Char('s') if key.modifiers == KeyModifiers::NONE => browse_s3(model),

        // Help
        code if opens_help(code) => {
            model.screen = Screen::Help;
            UpdateResult::no_effect(model)
        }

        // Search, or edit the search Enter kept
        KeyCode::Char('/') => {
            model.searching = true;
            UpdateResult::no_effect(model)
        }
        KeyCode::Esc if !model.search_query.is_empty() => {
            model.search_query.clear();
            apply_search(&mut model);
            UpdateResult::no_effect(model)
        }

        // Toggle readonly mode
        KeyCode::Char('r') => {
            model.mode.readonly = !model.mode.readonly;
            let msg = if model.mode.readonly {
                "Readonly mode enabled"
            } else {
                "Readonly mode disabled"
            };
            UpdateResult::with_effect(model, TuiEffect::debug(msg))
        }

        // Toggle console launch mode
        KeyCode::Char('c') if key.modifiers == KeyModifiers::NONE => {
            model.mode.console_launch = !model.mode.console_launch;
            let msg = if model.mode.console_launch {
                "Console launch enabled"
            } else {
                "Console launch disabled"
            };
            UpdateResult::with_effect(model, TuiEffect::debug(msg))
        }

        _ => UpdateResult::no_effect(model),
    }
}

fn update_search_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    match key.code {
        KeyCode::Esc => {
            model.searching = false;
            model.search_query.clear();
            apply_search(&mut model);
        }
        KeyCode::Enter => {
            model.searching = false;
        }
        KeyCode::Up | KeyCode::Down => {
            let total = model.profiles.filtered_profiles.len();
            model.profiles.selected_index =
                moved_selection(key.code, model.profiles.selected_index, total).unwrap_or(0);
        }
        _ => {
            if model.search_query.handle_key(key) {
                apply_search(&mut model);
            }
        }
    }
    UpdateResult::no_effect(model)
}

fn apply_search(model: &mut TuiModel) {
    let query = model.search_query.as_str().to_lowercase();
    model.profiles.filtered_profiles = model
        .profiles
        .all_profiles
        .iter()
        .filter(|row| query.is_empty() || row.name.to_lowercase().contains(&query))
        .cloned()
        .collect();
    model.profiles.selected_index = 0;
}

/// Handle key events in MFA input screen
fn update_mfa_input_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    match key.code {
        KeyCode::Esc => {
            model.screen = Screen::ProfileList;
            model.mfa_input = MfaInputModel::default();
            UpdateResult::no_effect(model)
        }

        KeyCode::Enter => {
            if model.mfa_input.value.len() == MFA_CODE_LEN {
                let prompt = std::mem::take(&mut model.mfa_input);
                request_role(
                    model,
                    prompt.profile,
                    Some(prompt.value),
                    prompt.console_only,
                    prompt.readonly,
                )
            } else {
                UpdateResult::no_effect(model)
            }
        }

        KeyCode::Char(c) if c.is_ascii_digit() => {
            if model.mfa_input.value.len() < MFA_CODE_LEN {
                model.mfa_input.value.push(c);
            }
            UpdateResult::no_effect(model)
        }

        KeyCode::Backspace => {
            model.mfa_input.value.pop();
            UpdateResult::no_effect(model)
        }

        _ => UpdateResult::no_effect(model),
    }
}

/// Handle key events over a box that only shows something
fn update_box_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    if closes_box(key.code) {
        model.screen = Screen::ProfileList;
    }
    UpdateResult::no_effect(model)
}

/// Handle key events in success screen
fn update_success_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    match key.code {
        KeyCode::Enter => {
            model.should_exit = true;
            UpdateResult::with_effect(model, TuiEffect::Exit)
        }
        // Back on the list: read the rows again for the MFA session the
        // assume may have cached.
        KeyCode::Esc => {
            model.screen = Screen::ProfileList;
            UpdateResult::with_effect(model, TuiEffect::LoadProfiles)
        }
        _ => UpdateResult::no_effect(model),
    }
}

/// Handle profiles loaded message
fn update_profiles_loaded(mut model: TuiModel, result: ProfilesLoadedResult) -> UpdateResult {
    model.profiles.loading = false;

    match result.profiles {
        Ok(profiles) => {
            // A reload keeps the search and the selected profile.
            let selected = model.selected_profile().map(str::to_owned);
            model.profiles.all_profiles = profiles;
            apply_search(&mut model);
            if let Some(index) = selected.and_then(|name| {
                model
                    .profiles
                    .filtered_profiles
                    .iter()
                    .position(|row| row.name == name)
            }) {
                model.profiles.selected_index = index;
            }
            let count = model.profiles.all_profiles.len();
            UpdateResult::with_effect(
                model,
                TuiEffect::debug(format!("Loaded {} profiles", count)),
            )
        }
        Err(err) => {
            model.next_screen = Some(Screen::Error(ErrorModel {
                message: err,
                console_fallback: None,
            }));
            UpdateResult::no_effect(model)
        }
    }
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
