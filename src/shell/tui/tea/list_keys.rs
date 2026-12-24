//! The keys of the home screen's list: moving, the tabs, the search, and what
//! is done to the selected row. Pure.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::add_provider::start_adding;
use super::connect_aws::start_connecting_aws;
use super::connect_rows::{ADD_SKILL, SKILL_ADDED};
use super::effects::TuiEffect;
use super::palette_items::PaletteTarget;
use super::requests::{browse_s3, leave_to, start_profile_action, stop_request};
use super::rows::{AwsProfile, Enter, HomeRow, RowId, login};
use super::update::{Handoff, Mode, Screen, TuiModel, UpdateResult, open_palette};
use crate::shell::tui::components::opens_help;

pub fn update_list_key(mut model: TuiModel, key: KeyEvent) -> UpdateResult {
    let list = &mut model.list;
    if list.searching {
        update_search(&mut model, key);
        return UpdateResult::no_effect(model);
    }
    match key.code {
        KeyCode::Esc if model.opening.is_some() => return stop_request(model),
        KeyCode::Esc => list.search.clear(),
        // Search, or edit the search Enter kept.
        KeyCode::Char('/') => list.searching = true,
        KeyCode::Char('a') => return open_palette(model, "connect "),
        code if opens_help(code) => model.screen = Screen::Help,
        code if let Some(tab) = list.tab.for_key(code) => list.tab = tab,
        code if list.move_selection(code) => {}
        KeyCode::Enter => {
            list.settle();
            if let Some(row) = list.selected_row().cloned() {
                return press_enter(model, row);
            }
        }
        KeyCode::Char(letter) if key.modifiers == KeyModifiers::NONE => {
            if let Some(row) = list.selected_row().cloned()
                && let Enter::Assume(profile) = row.enter
            {
                return press_letter(model, row.id, profile, letter);
            }
        }
        _ => {}
    }
    UpdateResult::no_effect(model)
}

/// A letter on an AWS profile. They do nothing on another row.
fn press_letter(mut model: TuiModel, at: RowId, profile: AwsProfile, letter: char) -> UpdateResult {
    if matches!(letter, 'o' | 's') {
        model.list.settle();
    }
    match letter {
        'o' => start_profile_action(model, at, &profile, true),
        's' => browse_s3(model, at),
        'r' => switch_mode(model, Mode::Readonly),
        'c' => switch_mode(model, Mode::AutoOpen),
        _ => UpdateResult::no_effect(model),
    }
}

/// Turn the mode on, or off.
pub fn switch_mode(mut model: TuiModel, mode: Mode) -> UpdateResult {
    let (is_on, name) = match mode {
        Mode::Readonly => (&mut model.mode.readonly, "Readonly mode"),
        Mode::AutoOpen => (&mut model.mode.console_launch, "Console launch"),
    };
    *is_on = !*is_on;
    let message = format!("{name} {}", if *is_on { "enabled" } else { "disabled" });
    UpdateResult::with_effect(model, TuiEffect::debug(message))
}

/// Enter always leads to the use of the row.
fn press_enter(mut model: TuiModel, row: HomeRow) -> UpdateResult {
    let here = PaletteTarget::press(row.id.clone(), KeyCode::Enter);
    match row.enter {
        Enter::Assume(profile) => return start_profile_action(model, row.id, &profile, false),
        Enter::Run(commands) => return leave_to(model, here, Handoff::Run(commands)),
        Enter::LogIn { source, then } => return run_then_say(model, here, login(&source), then),
        Enter::AddSkill => {
            let command = ADD_SKILL.map(str::to_owned).to_vec();
            return run_then_say(model, here, command, SKILL_ADDED.to_owned());
        }
        Enter::Connect(preset) => return start_adding(model, preset),
        Enter::ConnectAws => return start_connecting_aws(model),
        Enter::Explain(text) => model.screen = Screen::Explanation(text),
    }
    UpdateResult::no_effect(model)
}

/// Leave for one command, and come back to what to do after it.
fn run_then_say(
    model: TuiModel,
    here: PaletteTarget,
    command: Vec<String>,
    then: String,
) -> UpdateResult {
    let mut result = leave_to(model, here, Handoff::Run(vec![command]));
    // Read once the command is done; a failed one puts its error there.
    if result.model.handoff.is_some() {
        result.model.screen = Screen::Explanation(then);
    }
    result
}

fn update_search(model: &mut TuiModel, key: KeyEvent) {
    let list = &mut model.list;
    match key.code {
        KeyCode::Esc => {
            list.searching = false;
            list.search.clear();
        }
        KeyCode::Enter => list.keep_search(),
        KeyCode::Up | KeyCode::Down => {
            list.move_selection(key.code);
        }
        _ => {
            list.search.handle_key(key);
        }
    }
}

#[cfg(test)]
#[path = "list_keys_tests.rs"]
mod tests;
