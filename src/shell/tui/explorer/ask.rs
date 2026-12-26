//! A question to an AI about a response: the paths and their types that go with
//! it, and what is done with a paste, which is the answer.

use std::sync::Arc;

use crossterm::event::KeyEvent;

use super::effects::ExplorerEffect;
use super::jq_input::{JqInputModel, Preview};
use super::model::{ExplorerModal, ExplorerModel, Screen};
use super::update::preview_effect;
use crate::domain::functions::ask_prompt::{FailedCode, JqQuestion, Prompt, jq_prompt};
use crate::domain::functions::model_context::{FittedPrompt, fit_prompt};
use crate::domain::functions::pasted_answer::AnswerLanguage;
use crate::domain::types::asked_ai::AskedAi;
use crate::domain::types::json_shape::JsonShape;
use crate::domain::types::limits::ASK;
use crate::shell::tui::ask_box::{
    ANSWERED, AskAction, AskEffect, AskNews, AskedWith, NO_QUESTION, PASTED, Paste, SendTo,
    read_paste,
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

pub fn open(model: &mut ExplorerModel, mut from: Option<JqInputModel>) -> Vec<ExplorerEffect> {
    let Screen::Result(result) = &model.screen else {
        return Vec::new();
    };
    let Some(body) = &result.parsed_body else {
        model.notice = Some(NO_JSON.into());
        model.modal = from.map(ExplorerModal::JqInput);
        return Vec::new();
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
    model.modal = Some(ExplorerModal::Ask(AskModal {
        shape: Arc::new(JsonShape::from_value(body)),
        failed,
        from,
    }));
    vec![ExplorerEffect::Ai(model.ask.open())]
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
        AskAction::Stop => return vec![ExplorerEffect::Ai(AskEffect::Stop)],
        AskAction::Send(_) if model.ask.is_empty() && asked.failed.is_none() => {
            model.notice = Some(NO_QUESTION.into());
        }
        AskAction::Send(to) => return send(model, &asked, to),
        AskAction::Stay => {}
    }
    Vec::new()
}

fn send(model: &mut ExplorerModel, asked: &AskModal, to: SendTo) -> Vec<ExplorerEffect> {
    match to {
        SendTo::Clipboard => {
            let text = prompt(model, asked, ASK.schema_chars).text;
            vec![ExplorerEffect::CopyToClipboard { text }]
        }
        SendTo::Ai => {
            let prompt = fitted(model, asked).prompt.text;
            let send = model.ask.send(prompt);
            send.map(ExplorerEffect::Ai).into_iter().collect()
        }
    }
}

/// As much as the AI that Enter asks has room for.
fn fitted(model: &ExplorerModel, asked: &AskModal) -> FittedPrompt {
    let context = model.ask.named().and_then(AskedAi::context);
    fit_prompt(context, |schema_chars| prompt(model, asked, schema_chars))
}

fn prompt(model: &ExplorerModel, asked: &AskModal, schema_chars: usize) -> Prompt {
    jq_prompt(&JqQuestion {
        question: model.ask.question.as_str(),
        failed: asked.failed.as_ref(),
        shape: &asked.shape,
        schema_chars,
    })
}

/// What the box says of it.
pub fn asked_with(model: &ExplorerModel, asked: &AskModal) -> AskedWith {
    let FittedPrompt { prompt, is_cut } = fitted(model, asked);
    AskedWith {
        contents: Ok(prompt.contents),
        is_cut,
        notes: Vec::new(),
        code: "filter",
        has_failed: asked.failed.is_some(),
    }
}

/// The answer of an AI goes where a pasted one does.
pub fn on_news(model: &mut ExplorerModel, news: AskNews) -> Vec<ExplorerEffect> {
    match model.ask.take_news(news, AnswerLanguage::Jq) {
        Some(filter) => write_filter(model, Paste::Answer(filter), ANSWERED),
        None => Vec::new(),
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
    let mut effects = write_filter(model, read, PASTED);
    effects.extend(model.ask.stop_asking().map(ExplorerEffect::Ai));
    effects
}

/// Open the box of the filter with what `paste` does to the one that is there.
fn write_filter(model: &mut ExplorerModel, paste: Paste, notice: &str) -> Vec<ExplorerEffect> {
    let Screen::Result(result) = &model.screen else {
        return Vec::new();
    };
    let mut input = match model.modal.take() {
        Some(ExplorerModal::JqInput(input)) => input,
        Some(ExplorerModal::Ask(AskModal {
            from: Some(input), ..
        })) => input,
        _ => result.filter_box(result.jq.clone().unwrap_or_default()),
    };
    model.notice = matches!(paste, Paste::Answer(_)).then(|| notice.into());
    input.paste(|line| match paste {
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
