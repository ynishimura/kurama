//! A question to an AI about a response: the paths and their types that go with
//! it, and what is done with a paste, which is the answer.

use std::sync::Arc;

use crossterm::event::KeyEvent;

use super::effects::ExplorerEffect;
use super::jq_input::{JqInputModel, Preview};
use super::model::{ExplorerModal, ExplorerModel, Screen};
use super::update::preview_effect;
use crate::domain::functions::ask_prompt::{FailedCode, JqQuestion, Prompt, jq_prompt};
use crate::domain::functions::pasted_answer::AnswerLanguage;
use crate::domain::types::json_shape::JsonShape;
use crate::shell::tui::ask_box::{
    AskAction, AskStep, AskedWith, NO_QUESTION, PASTED, Paste, read_paste,
};

pub const NO_JSON: &str = "the response is not JSON";

/// The box of a question; `AskBox` has what is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskModal {
    shape: Arc<JsonShape>,
    failed: Option<FailedCode>,
    /// The filter box that it was opened from, and closes to.
    from: Option<JqInputModel>,
}

pub fn open(model: &mut ExplorerModel, mut from: Option<JqInputModel>) {
    let Screen::Result(result) = &model.screen else {
        return;
    };
    let Some(body) = &result.parsed_body else {
        model.notice = Some(NO_JSON.into());
        model.modal = from.map(ExplorerModal::JqInput);
        return;
    };
    let last = match (&from, &result.jq_output) {
        (Some(input), _) => match &input.preview {
            Preview::Output(Err(error)) => Some((input.as_str().trim(), error)),
            _ => None,
        },
        (None, Some(Err(error))) => result.jq.as_deref().map(|filter| (filter, error)),
        (None, _) => None,
    };
    let failed = last.map(|(filter, error)| FailedCode {
        code: filter.to_owned(),
        error: reason(filter, error).to_owned(),
    });
    if let Some(input) = &mut from {
        input.input.settle();
    }
    model.ask.step = AskStep::Question;
    model.modal = Some(ExplorerModal::Ask(AskModal {
        shape: Arc::new(JsonShape::from_value(body)),
        failed,
        from,
    }));
}

/// What is wrong with a filter, without the filter that the engine repeats: it
/// is on the screen, and can be of many lines.
pub fn reason<'a>(filter: &str, error: &'a str) -> &'a str {
    let repeated = format!("invalid jq filter {filter:?}: ");
    error.strip_prefix(&repeated).unwrap_or(error)
}

pub fn on_key(model: &mut ExplorerModel, asked: AskModal, key: KeyEvent) -> Vec<ExplorerEffect> {
    match model.ask.handle_key(key) {
        AskAction::Close => {
            // The preview of that box ended when this one was opened.
            let effects = match (&asked.from, &model.screen) {
                (Some(input), Screen::Result(result)) => preview_effect(input, result),
                _ => Vec::new(),
            };
            model.modal = asked.from.map(ExplorerModal::JqInput);
            return effects;
        }
        AskAction::Copy if model.ask.is_empty() && asked.failed.is_none() => {
            model.notice = Some(NO_QUESTION.into());
        }
        AskAction::Copy => {
            let text = prompt(model, &asked).text;
            return vec![ExplorerEffect::CopyToClipboard { text }];
        }
        AskAction::Stay => {}
    }
    Vec::new()
}

fn prompt(model: &ExplorerModel, asked: &AskModal) -> Prompt {
    jq_prompt(&JqQuestion {
        question: model.ask.question.as_str(),
        failed: asked.failed.as_ref(),
        shape: &asked.shape,
    })
}

/// What the box says of it.
pub fn asked_with(model: &ExplorerModel, asked: &AskModal) -> AskedWith {
    AskedWith {
        contents: Ok(prompt(model, asked).contents),
        notes: Vec::new(),
        code: "filter",
        has_failed: asked.failed.is_some(),
    }
}

/// A paste on a response is the answer: its filter takes the place of the one
/// there, with its preview, for the person to look at from its first line.
pub fn on_paste(model: &mut ExplorerModel, pasted: &str) -> Vec<ExplorerEffect> {
    let Screen::Result(result) = &model.screen else {
        return Vec::new();
    };
    let typed = match &model.modal {
        Some(ExplorerModal::JqInput(input)) => Some(&input.input),
        _ => None,
    };
    let read = match read_paste(pasted, AnswerLanguage::Jq, typed) {
        _ if result.parsed_body.is_none() => Paste::Refused(NO_JSON),
        read => read,
    };
    if let Paste::Refused(why) = read {
        model.notice = Some(why.into());
        return Vec::new();
    }
    let mut input = match model.modal.take() {
        Some(ExplorerModal::JqInput(input)) => input,
        Some(ExplorerModal::Ask(AskModal {
            from: Some(input), ..
        })) => input,
        _ => result.filter_box(result.jq.clone().unwrap_or_default()),
    };
    model.notice = matches!(read, Paste::Answer(_)).then(|| PASTED.into());
    input.paste(|line| match read {
        Paste::Answer(filter) => line.replace(filter, 0),
        Paste::Text(text) => line.insert_paste(&text),
        Paste::Refused(_) => {}
    });
    let effects = preview_effect(&input, result);
    model.modal = Some(ExplorerModal::JqInput(input));
    effects
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
