//! The dialog that adds a provider: what `kurama preset setup` needs, asked
//! one at a time, then the sections it would write, then the save. Pure: what
//! to ask next, what is refused and what would be written are the answers of
//! the command line's own plan (`provider_writer`), asked for after every
//! answer.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::effects::TuiEffect;
use super::palette::Palette;
use super::palette_items::{Place, show};
use super::sources::{Enter, SourceRow, Tab};
use super::update::{Screen, TuiModel, UpdateResult};
use crate::domain::functions::preset_inputs::is_literal_secret;
use crate::domain::functions::preset_render::PresetRequest;
use crate::domain::types::preset::{Input, Preset};
use crate::shell::cli::commands::preset::parse_name;
use crate::shell::tui::components::LineInput;
use crate::shell::tui::components::list_navigation::moved_selection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddProvider {
    pub preset: &'static Preset,
    pub step: Step,
    /// What was answered before `step`, in its order.
    answered: Vec<Question>,
    /// What `Esc` went back from, asked again with what was typed.
    left: Vec<Question>,
    /// The palette the provider was chosen in, open again after the last
    /// `Esc`.
    pub chosen_in: Option<Palette>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The configuration is being read for the first question.
    Reading,
    Ask(Question),
    /// What the save would write, and what to know before it.
    Preview {
        lines: Vec<String>,
        scroll: usize,
    },
    /// Nothing was written; why.
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    pub asked: Asked,
    pub input: LineInput,
    /// Why the answer before was not taken.
    pub refusal: Option<String>,
    /// How to come by the answer.
    pub help: Vec<String>,
    /// The first line of `help` on a terminal that does not show all of it.
    pub scroll: usize,
}

/// What a question is about: one `--set`, the name of a second account (its
/// `--as`, and `--auth-as` for a credential of its own) or `--auth-as` alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Input(&'static Input),
    ApiName,
    AuthName,
}

/// What the plan says of the answers so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedProvider {
    Asks {
        input: &'static Input,
        help: Vec<String>,
    },
    /// The answer to `asked` has to be another one.
    Refuses {
        asked: Asked,
        why: String,
    },
    Previews(Vec<String>),
    Failed(String),
}

/// A secret typed in place of its reference must not come out with the
/// model.
impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let typed = (!self.input.is_empty()).then_some("[REDACTED]");
        f.debug_struct("Question")
            .field("asked", &self.asked)
            .field("input", &typed)
            .field("refusal", &self.refusal)
            .field("help", &self.help)
            .finish()
    }
}

impl Asked {
    /// The value is a secret's reference: one that is refused may be the
    /// secret itself.
    pub fn is_secret(self) -> bool {
        matches!(self, Self::Input(input) if input.secret.is_some())
    }
}

/// What a secret typed in place of its reference leads to.
pub fn literal_refusal(noun: &str) -> String {
    format!(
        "This is not a reference, so it was discarded: not saved, not logged, not sent. If it \
         was a real {noun}, it was visible here while you typed."
    )
}

impl Question {
    fn new(asked: Asked, text: &str, help: Vec<String>) -> Self {
        Self {
            asked,
            input: text.into(),
            refusal: None,
            help,
            scroll: 0,
        }
    }

    /// A secret typed in place of its reference.
    fn is_literal(&self) -> bool {
        self.asked.is_secret() && is_literal_secret(self.answer())
    }

    fn answer(&self) -> &str {
        self.input.as_str().trim()
    }

    fn refuse(&mut self, why: String) {
        if self.asked.is_secret() {
            self.input.clear();
        }
        self.refusal = Some(why);
    }
}

impl AddProvider {
    /// The request of `kurama preset setup` with the answers so far.
    pub fn request(&self) -> PresetRequest {
        let current = match &self.step {
            Step::Ask(question) => Some(question),
            _ => None,
        };
        let mut request = PresetRequest::default();
        for question in self.answered.iter().chain(current) {
            let answer = question.answer().to_owned();
            match question.asked {
                Asked::ApiName => {
                    request.auth_name = Some(answer.clone());
                    request.api_name = Some(answer);
                }
                Asked::AuthName => request.auth_name = Some(answer),
                Asked::Input(input) => {
                    request.inputs.insert(input.key.to_owned(), answer);
                }
            }
        }
        request
    }

    fn api_name(&self) -> String {
        self.request().api_name(self.preset).to_owned()
    }

    fn auth_name(&self) -> String {
        self.request().auth_name(self.preset).to_owned()
    }

    /// Go on to `step`; a question that was on screen is answered.
    fn advance(&mut self, step: Step) {
        if let Step::Ask(mut question) = std::mem::replace(&mut self.step, step) {
            question.refusal = None;
            self.answered.push(question);
        }
    }

    /// Ask for another answer to `asked`, starting from the one refused.
    fn ask_again(&mut self, asked: Asked, why: String) {
        if let Step::Ask(question) = &mut self.step
            && question.asked == asked
        {
            question.refuse(why);
            return;
        }
        let refused = match asked {
            Asked::ApiName => self.api_name(),
            Asked::AuthName => self.auth_name(),
            Asked::Input(input) => {
                let given = self.request().inputs.remove(input.key);
                given.unwrap_or_default()
            }
        };
        let mut question = Question::new(asked, &refused, Vec::new());
        question.refuse(why);
        self.advance(Step::Ask(question));
    }

    fn plan(&self) -> TuiEffect {
        TuiEffect::PlanProvider {
            preset: self.preset,
            request: self.request(),
        }
    }
}

/// Open the dialog for `preset`.
pub fn start_adding(mut model: TuiModel, preset: &'static Preset) -> UpdateResult {
    let dialog = AddProvider {
        preset,
        step: Step::Reading,
        answered: Vec::new(),
        left: Vec::new(),
        chosen_in: None,
    };
    let plan = dialog.plan();
    model.screen = Screen::AddProvider(dialog);
    UpdateResult::with_effect(model, plan)
}

/// A key on the open dialog: `Esc`, and `q` where nothing is typed, goes one
/// step back, and out of the first.
pub fn update_add_provider_key(mut model: TuiModel, key: KeyEvent) -> UpdateResult {
    let Screen::AddProvider(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    let typing = matches!(dialog.step, Step::Ask(_));
    if key.code == KeyCode::Esc || (key.code == KeyCode::Char('q') && !typing) {
        match dialog.answered.pop() {
            Some(question) => {
                let left = std::mem::replace(&mut dialog.step, Step::Ask(question));
                if let Step::Ask(left) = left
                    && !left.is_literal()
                {
                    dialog.left.push(left);
                }
            }
            None => {
                model.palette = dialog.chosen_in.take();
                model.screen = Screen::ProfileList;
            }
        }
        return UpdateResult::no_effect(model);
    }
    let effect = match &mut dialog.step {
        Step::Ask(question) if key.code == KeyCode::Enter => match check_answer(question) {
            Answer::Missing => None,
            Answer::Refused(why) => {
                question.refuse(why);
                None
            }
            Answer::Given => Some(dialog.plan()),
        },
        Step::Ask(question) if !matches!(key.code, KeyCode::Up | KeyCode::Down) => {
            question.input.handle_key(key);
            None
        }
        // Not Enter: the one that gave the last answer may be held.
        Step::Preview { .. }
            if (key.code, key.modifiers) == (KeyCode::Char('s'), KeyModifiers::CONTROL) =>
        {
            Some(TuiEffect::SaveProvider)
        }
        Step::Ask(Question { help, scroll, .. })
        | Step::Preview {
            lines: help,
            scroll,
        } => {
            if let Some(line) = moved_selection(key.code, *scroll, help.len()) {
                *scroll = line;
            }
            None
        }
        Step::Failed(_) if key.code == KeyCode::Enter => Some(dialog.plan()),
        Step::Failed(_) | Step::Reading => None,
    };
    UpdateResult {
        model,
        effects: effect.into_iter().collect(),
    }
}

enum Answer {
    Missing,
    Refused(String),
    Given,
}

/// The check of a name is the one of `--as`, made before the plan as there.
fn check_answer(question: &Question) -> Answer {
    let answer = question.answer();
    match question.asked {
        _ if answer.is_empty() => Answer::Missing,
        Asked::ApiName | Asked::AuthName => match parse_name(answer) {
            Ok(_) => Answer::Given,
            Err(why) => Answer::Refused(why),
        },
        Asked::Input(_) => Answer::Given,
    }
}

/// Go where the plan of the answers leads.
pub fn update_provider_planned(mut model: TuiModel, planned: PlannedProvider) -> UpdateResult {
    if let Screen::AddProvider(dialog) = &mut model.screen {
        match planned {
            PlannedProvider::Asks { input, help } => {
                let mut question = Question::new(Asked::Input(input), "", help);
                let left = dialog
                    .left
                    .iter()
                    .rposition(|left| left.asked == question.asked);
                if let Some(index) = left {
                    question.input = dialog.left.remove(index).input;
                }
                dialog.advance(Step::Ask(question));
            }
            PlannedProvider::Refuses { asked, why } => dialog.ask_again(asked, why),
            PlannedProvider::Previews(lines) => {
                dialog.advance(Step::Preview { lines, scroll: 0 });
            }
            PlannedProvider::Failed(why) => dialog.advance(Step::Failed(why)),
        }
    }
    UpdateResult::no_effect(model)
}

/// The rows are read again: stand on the new one whose Enter comes first, the
/// login while there is no token, else the API.
/// `saved` is what has to be done before it works.
pub fn update_provider_saved(
    mut model: TuiModel,
    saved: Result<Option<&'static str>, String>,
) -> UpdateResult {
    let Screen::AddProvider(dialog) = &mut model.screen else {
        return UpdateResult::no_effect(model);
    };
    let first_step = match saved {
        Ok(first_step) => first_step,
        Err(why) => {
            dialog.step = Step::Failed(why);
            return UpdateResult::no_effect(model);
        }
    };
    let (api, auth) = (dialog.api_name(), dialog.auth_name());
    let example = dialog.preset.api.example;
    let shell = format!("it from a shell:\n\n  kurama api {api} {example}");
    model.screen = Screen::ProfileList;
    // The new API may have a description on disk.
    model.palette_files = None;
    let place = |tab, name| Place::Row { tab, name };
    show(&mut model, &place(Tab::Api, api.clone()));
    let wants_login = |row: &SourceRow| {
        row.name == auth && matches!(row.enter, Enter::Run(_)) && !row.state.starts_with("valid")
    };
    if model.sources.auth.rows.iter().any(wants_login) {
        show(&mut model, &place(Tab::Auth, auth));
    }
    let list = model.sources.list(model.tab);
    let row = list.and_then(|list| list.rows.get(list.selected));
    let run = row
        .filter(|row| matches!(row.enter, Enter::Run(_)))
        .map(|row| match model.tab {
            Tab::Auth => format!("{}; then 3 shows its API {api}", row.next),
            _ => row.next.clone(),
        });
    let explain = |text| Screen::Explanation(format!("Added. {text}"));
    match (first_step, run) {
        (None, Some(next)) => model.notice = Some(format!("Added. {next}")),
        (None, None) => model.screen = explain(format!("Call {shell}")),
        (Some(first), Some(next)) => {
            model.screen = explain(format!("First {first}\n\nThen {next}"));
        }
        (Some(first), None) => {
            model.screen = explain(format!("First {first}\n\nThen call {shell}"));
        }
    }
    UpdateResult::no_effect(model)
}

#[cfg(test)]
#[path = "add_provider_tests.rs"]
mod tests;
