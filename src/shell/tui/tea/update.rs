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
use super::connect_aws::{ConnectAws, update_connect_aws, update_connect_aws_key};
use super::effects::TuiEffect;
use super::home_list::{HomeList, LoadedRows, Tab};
use super::list_keys::update_list_key;
use super::messages::{CodeAsked, TuiMessage};
use super::palette::{Palette, PaletteFiles, update_palette_key};
use super::palette_items::{PaletteTarget, model_items};
use super::requests::{
    Assuming, Opening, RoleRequest, request_role, stop_request, update_assume_role_completed,
    update_browser_opened, update_console_url_generated,
};
use crate::domain::types::request_history::HistoryEntry;
use crate::domain::types::{SsoPortal, Timestamp};
use crate::shell::tui::clicks::ClickTarget;
use crate::shell::tui::components::closes_box;
use crossterm::event::{KeyCode, KeyModifiers};

/// Length of a TOTP code.
pub const MFA_CODE_LEN: usize = 6;

/// TUI Model - Application state
#[derive(Debug, Clone)]
pub struct TuiModel {
    /// Current screen/view state
    pub screen: Screen,
    /// Everything that can be used or connected.
    pub list: HomeList,
    /// Why the profiles could not be read the last time, which is said once.
    pub profiles_failed: Option<String>,
    /// MFA input state
    pub mfa_input: MfaInputModel,
    /// Application mode settings
    pub mode: AppMode,
    /// Whether the app should exit
    pub should_exit: bool,
    /// The clock as of the last tick, for the time a session has left.
    pub now: Timestamp,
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
    /// `kurama <args>` for each (`login`, the API or database explorer), until
    /// one fails.
    Run(Vec<Vec<String>>),
    /// `kurama login <source>`, and then the role that was asked for.
    SignIn { source: String, then: RoleRequest },
    /// The sign-in of the dialog that connects AWS. `force`: whatever login is
    /// there.
    ConnectAws { portal: SsoPortal, force: bool },
    /// `kurama api <API>` with the form of `entry` open.
    Explore { api: String, entry: HistoryEntry },
}

/// Current screen being displayed
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// The list, with nothing over it.
    Home,
    MfaInput,
    Assuming(Assuming),
    Success(SuccessModel),
    Error(ErrorModel),
    Help,
    /// What to know of a row Enter has nothing to run for, until it is closed.
    Explanation(String),
    AddProvider(Box<AddProvider>),
    ConnectAws(Box<ConnectAws>),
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppMode {
    pub readonly: bool,
    pub console_launch: bool,
}

/// One of the settings of [`AppMode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Readonly,
    AutoOpen,
}

impl TuiModel {
    /// Create a new TUI model with initial state
    pub fn new(readonly: bool, console_launch: bool) -> Self {
        Self {
            screen: Screen::Home,
            list: HomeList::default(),
            profiles_failed: None,
            mfa_input: MfaInputModel::default(),
            mode: AppMode {
                readonly,
                console_launch,
            },
            should_exit: false,
            now: Timestamp::UNIX_EPOCH,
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
            Screen::Home => self.list.searching,
            Screen::MfaInput => true,
            Screen::AddProvider(dialog) => matches!(dialog.step, Step::Ask(_)),
            Screen::ConnectAws(dialog) => dialog.takes_text(),
            Screen::Assuming(_)
            | Screen::Success(_)
            | Screen::Error(_)
            | Screen::Help
            | Screen::Explanation(_) => false,
        }
    }

    /// The list, with nothing being typed into it.
    fn shows_the_list(&self) -> bool {
        self.screen == Screen::Home && !self.list.searching && self.palette.is_none()
    }

    /// Put `action` first among what the palette offers without a query.
    pub fn remember(&mut self, action: PaletteTarget) {
        self.used.retain(|used| *used != action);
        self.used.insert(0, action);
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
    model.list.first = model.list.first.min(model.list.selected_index());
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
        TuiMessage::RowsLoaded(loaded) => update_rows_loaded(model, loaded),
        TuiMessage::AssumeRoleCompleted(result) => update_assume_role_completed(model, result),
        TuiMessage::ConsoleUrlGenerated(result) => update_console_url_generated(model, result),
        TuiMessage::BrowserOpened(result) => update_browser_opened(model, result),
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
        TuiMessage::ConnectAws(answer) => update_connect_aws(model, answer),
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
    if palette_key && model.screen == Screen::Home && !model.list.searching {
        return open_palette(model, "");
    }
    let q_quits = match model.screen {
        Screen::Home => !model.list.searching,
        Screen::Help | Screen::Error(_) | Screen::Explanation(_) => false,
        // It may be in a text that is pasted.
        Screen::MfaInput | Screen::AddProvider(_) | Screen::ConnectAws(_) => false,
        Screen::Assuming(_) | Screen::Success(_) => true,
    };
    if q_quits && (key.code, key.modifiers) == (KeyCode::Char('q'), KeyModifiers::NONE) {
        return update_quit(model);
    }

    match model.screen {
        Screen::Home => update_list_key(model, key),
        Screen::MfaInput => update_mfa_input_key(model, key),
        Screen::Help | Screen::Error(_) | Screen::Explanation(_) => update_box_key(model, key),
        Screen::Success(_) => update_success_key(model, key),
        Screen::Assuming(_) if key.code == KeyCode::Esc => stop_request(model),
        Screen::Assuming(_) => UpdateResult::no_effect(model),
        Screen::AddProvider(_) => update_add_provider_key(model, key),
        Screen::ConnectAws(_) => update_connect_aws_key(model, key),
    }
}

/// Select what was clicked: a row of the palette while it is open, else a
/// tab or a row of its list. A search being typed is kept as its filter.
fn update_click(model: &mut TuiModel, target: ClickTarget) {
    model.notice = None;
    if model.list.searching {
        model.list.keep_search();
    }
    match target {
        ClickTarget::Tab(index) => model.list.tab = Tab::every().nth(index).unwrap_or_default(),
        ClickTarget::Row { row, first } => {
            if let Some(palette) = &mut model.palette {
                (palette.selected, palette.first) = (row, first);
                return;
            }
            if let Screen::ConnectAws(dialog) = &mut model.screen {
                (dialog.picker.selected, dialog.picker.first) = (row, first);
                return;
            }
            model.list.select(row);
            model.list.first = first;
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

/// Handle key events in MFA input screen
fn update_mfa_input_key(mut model: TuiModel, key: crossterm::event::KeyEvent) -> UpdateResult {
    match key.code {
        KeyCode::Esc => {
            model.screen = Screen::Home;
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
    if !closes_box(key.code) {
        return UpdateResult::no_effect(model);
    }
    let is_help = matches!(model.screen, Screen::Help);
    model.screen = Screen::Home;
    // What it asked for may be done in another terminal by now.
    let effect = (!is_help).then_some(TuiEffect::LoadRows);
    UpdateResult::with_effects(model, effect.into_iter().collect())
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
            model.screen = Screen::Home;
            UpdateResult::with_effect(model, TuiEffect::LoadRows)
        }
        _ => UpdateResult::no_effect(model),
    }
}

/// Every row was read, for the first time or again.
fn update_rows_loaded(mut model: TuiModel, loaded: LoadedRows) -> UpdateResult {
    model.list.load(loaded.rows, loaded.more);
    if loaded.profiles_failed != model.profiles_failed {
        model.profiles_failed = loaded.profiles_failed;
        if let Some(message) = model.profiles_failed.clone() {
            model.next_screen = Some(Screen::Error(ErrorModel {
                message,
                console_fallback: None,
            }));
        }
    }
    UpdateResult::no_effect(model)
}

#[cfg(test)]
#[path = "update_tests.rs"]
mod tests;
