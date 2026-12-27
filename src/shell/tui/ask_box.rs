//! The box that takes a question for an AI: it goes to one that is on this
//! computer, or to the clipboard, with what the AI has to know, and the answer
//! comes back, or is pasted. The explorers of tables and of an API share it; what
//! goes with the question is theirs.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::components::line_input::CURSOR;
use super::components::{LineInput, Modal, closes_box, fit, wrap};
use super::theme::{self, Tone};
use crate::domain::functions::ask_prompt::{Prompt, is_prompt};
use crate::domain::functions::model_context::{FittedPrompt, fit_prompt};
use crate::domain::functions::pasted_answer::{AnswerLanguage, PastedAnswer, read_answer};
use crate::domain::functions::terminal_text::{one_line, safe_text};
use crate::domain::types::asked_ai::AskedAi;

pub const BOX_TITLE: &str = "Ask an AI";

pub const NO_QUESTION: &str = "type what you want to know first";
const LOOKING: &str = "Looking for an AI to ask… Ctrl-Y copies the question.";
pub const PASTED_PROMPT: &str = "that is the question; paste the AI's answer to it";
pub const NO_STATEMENT: &str = "no statement in that paste; nothing is changed";
pub const NO_FILTER: &str = "no filter in that paste; nothing is changed";
pub const PASTED: &str = "pasted; look at it, then Enter runs it";
pub const ANSWERED: &str = "answered; look at it, then Enter runs it";

const QUESTION_HINTS: [(&str, &str); 3] =
    [("type", "question"), ("Enter", "copy"), ("Esc", "cancel")];
const ASK_ONE_HINTS: [(&str, &str); 4] = [
    ("type", "question"),
    ("Enter", "ask"),
    ("^Y", "copy"),
    ("Esc", "cancel"),
];
const ASK_ONE_OF_HINTS: [(&str, &str); 5] = [
    ("type", "question"),
    ("Enter", "ask"),
    ("Tab", "next AI"),
    ("^Y", "copy"),
    ("Esc", "cancel"),
];
const LOOKING_HINTS: [(&str, &str); 3] = [("type", "question"), ("^Y", "copy"), ("Esc", "cancel")];
const WAITING_HINTS: [(&str, &str); 1] = [("Esc", "cancel")];
const ASKING_HINTS: [(&str, &str); 1] = [("Esc", "stop")];
const COPIED_HINTS: [(&str, &str); 3] = [
    ("paste", "the answer"),
    ("Enter", "copy again"),
    ("Esc", "close"),
];

/// Lines of the question that are shown, the ones up to the cursor. All of the
/// box fits a terminal of 24 lines.
const QUESTION_ROWS: usize = 5;
/// The same over what an AI said.
const REPLIED_QUESTION_ROWS: usize = 2;
/// Of a note, which can name a file, and of what a tool failed with.
const NOTE_ROWS: usize = 3;
/// Of an answer that is no statement.
const REPLY_ROWS: usize = 4;

/// Where a question goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendTo {
    Clipboard,
    /// The one that the box names.
    Ai,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AskStep {
    #[default]
    Question,
    /// It goes there once what goes with it has been read.
    Waiting(SendTo),
    /// The AI has had it for so many seconds.
    Asking(u64),
    /// It is answered, or on the clipboard, and the next paste is the answer.
    Sent,
}

/// What came of asking, where it was no statement or filter.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Reply {
    Text { by: String, text: String },
    Failure { by: String, why: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AskBox {
    /// Kept while the box is closed, for a correction.
    pub question: LineInput,
    pub step: AskStep,
    /// The AIs that were found the last time, the first one to ask first.
    found: Vec<AskedAi>,
    is_looking: bool,
    /// The one that Enter asks.
    named: Option<AskedAi>,
    /// `Tab` named it, so it is named the next time too.
    is_chosen: bool,
    reply: Option<Reply>,
}

pub enum AskAction {
    Stay,
    Send(SendTo),
    /// The AI is asked no more.
    Stop,
    Close,
}

/// What the runtime does for the box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskEffect {
    Find,
    Send { ai: AskedAi, prompt: String },
    Stop,
}

/// What comes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskNews {
    Found(Vec<AskedAi>),
    /// Whole seconds that the answer has taken.
    Waited(u64),
    /// What the AI said, or why there is no answer.
    Answered(Result<String, String>),
}

/// What goes with the question.
pub struct AskedWith {
    /// `4 tables, 31 columns, no rows`, or what is being read for it.
    pub contents: Result<String, String>,
    /// The AI has no room for all of it.
    pub is_cut: bool,
    /// What is not in it.
    pub notes: Vec<String>,
    /// `statement` or `filter`.
    pub code: &'static str,
    /// Whether the last one failed.
    pub has_failed: bool,
}

impl AskedWith {
    /// All of it, as it follows who gets the question.
    fn told(&self) -> String {
        let failed = format!("the failed {}, its error", self.code);
        match (&self.contents, self.has_failed) {
            (Ok(contents), false) => format!("with {contents}"),
            (Ok(contents), true) => format!("with {failed}, {contents}"),
            (Err(reading), false) => format!("after {reading}"),
            (Err(reading), true) => format!("with {failed}, and after {reading}"),
        }
    }
}

/// What a paste does to the statement or filter there.
pub enum Paste {
    /// It takes its place.
    Answer(String),
    /// It is typed into it.
    Text(String),
    Refused(&'static str),
}

/// Read a paste; `typed` is the statement or filter where it has the keys. A
/// code block is the answer in any case, and so is a whole statement or filter
/// unless the person is in the middle of a change. Any other text goes where the
/// cursor is, but not before what is there: a sentence of the AI is no part of it.
pub fn read_paste(pasted: &str, language: AnswerLanguage, typed: Option<&LineInput>) -> Paste {
    let is_edited = typed.is_some_and(LineInput::is_edited);
    let takes_text = typed.is_some_and(|input| input.is_empty() || input.cursor() > 0);
    match read_answer(pasted, language) {
        _ if is_prompt(pasted) => Paste::Refused(PASTED_PROMPT),
        PastedAnswer::Block(code) => Paste::Answer(code),
        PastedAnswer::Code(code) if !is_edited => Paste::Answer(code),
        PastedAnswer::Code(text) | PastedAnswer::Text(text) if is_edited || takes_text => {
            Paste::Text(text)
        }
        _ => Paste::Refused(match language {
            AnswerLanguage::Sql => NO_STATEMENT,
            AnswerLanguage::Jq => NO_FILTER,
        }),
    }
}

/// Whether the key asks an AI: `a`, or `Ctrl-G` where an `a` is typed.
pub fn asks_ai(key: KeyEvent, typing: bool) -> bool {
    match key.code {
        KeyCode::Char('g') => key.modifiers == KeyModifiers::CONTROL,
        KeyCode::Char('a') => key.modifiers.is_empty() && !typing,
        _ => false,
    }
}

fn paragraph(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    let lines = wrap(text, width).into_iter();
    lines.map(|line| Line::styled(line, style)).collect()
}

/// What is not in the question.
fn note_lines(with: &AskedWith, width: usize) -> Vec<Line<'static>> {
    let lines = |note: &String| {
        let note = fit(note, NOTE_ROWS * width);
        paragraph(&note, width, Tone::Warning.style())
    };
    with.notes.iter().flat_map(lines).collect()
}

fn copied_lines(with: &AskedWith, width: usize) -> Vec<Line<'static>> {
    let copied = format!("Copied {}.", with.told());
    let mut body = paragraph(&copied, width, Tone::Success.style());
    body.extend(note_lines(with, width));
    body.push(Line::default());
    for step in [
        "1. Paste it into your AI.",
        "2. Copy the answer: all of it, or only the code.",
        "3. Paste it here. Look at it, and Enter runs it.",
    ] {
        body.extend(paragraph(step, width, theme::plain()));
    }
    body
}

impl AskBox {
    /// Whether there is nothing to ask yet.
    pub fn is_empty(&self) -> bool {
        self.question.as_str().trim().is_empty()
    }

    pub fn takes_text(&self) -> bool {
        self.step == AskStep::Question
    }

    pub fn is_asking(&self) -> bool {
        matches!(self.step, AskStep::Asking(_))
    }

    /// The one that Enter asks.
    #[cfg(test)]
    pub fn named(&self) -> Option<&AskedAi> {
        self.named.as_ref()
    }

    /// Take a question, and look for who can answer it.
    pub fn open(&mut self) -> AskEffect {
        self.step = AskStep::Question;
        self.reply = None;
        let named = self.named.as_ref();
        if !(self.is_chosen && named.is_some_and(|ai| self.found.contains(ai))) {
            self.is_chosen = false;
            self.named = self.found.first().cloned();
        }
        self.is_looking = true;
        AskEffect::Find
    }

    /// The question of another response is another one. Who is asked stays.
    pub fn forget_question(&mut self) {
        self.question = LineInput::default();
        self.step = AskStep::Question;
    }

    /// Where the question goes, or went.
    pub fn goes_to(&self) -> SendTo {
        match (self.step, &self.named) {
            (AskStep::Waiting(to), _) => to,
            (AskStep::Sent, _) | (AskStep::Question, None) => SendTo::Clipboard,
            (AskStep::Question, Some(_)) | (AskStep::Asking(_), _) => SendTo::Ai,
        }
    }

    /// As much of what `write` makes as there is room for where it goes.
    pub fn fit(&self, to: SendTo, write: impl Fn(usize) -> Prompt) -> FittedPrompt {
        let context = match to {
            SendTo::Clipboard => None,
            SendTo::Ai => self.named.as_ref().and_then(AskedAi::context),
        };
        fit_prompt(context, write)
    }

    /// Give the one that is named the prompt.
    pub fn send(&mut self, prompt: String) -> AskEffect {
        self.step = AskStep::Asking(0);
        self.reply = None;
        let ai = self.named.clone().expect("Enter asks the one it names");
        AskEffect::Send { ai, prompt }
    }

    /// The answer was pasted, so an AI that has the question is asked no more.
    pub fn stop_asking(&mut self) -> Option<AskEffect> {
        let stop = self.is_asking().then_some(AskEffect::Stop)?;
        self.step = AskStep::Sent;
        Some(stop)
    }

    /// Take what came of an effect: the statement or filter of an answer, which
    /// goes where a pasted one does.
    pub fn take_news(&mut self, news: AskNews, language: AnswerLanguage) -> Option<String> {
        let answer = match news {
            AskNews::Found(found) => {
                self.is_looking = false;
                // It is no other one while the person looks at it.
                self.named = self.named.take().or_else(|| found.first().cloned());
                self.found = found;
                return None;
            }
            AskNews::Waited(seconds) => {
                self.step = AskStep::Asking(seconds);
                return None;
            }
            AskNews::Answered(answer) => answer,
        };
        let by = self.named.as_ref().map(AskedAi::name).unwrap_or_default();
        self.step = AskStep::Question;
        self.reply = Some(match answer {
            Err(why) => Reply::Failure { by, why },
            Ok(text) => match read_answer(&text, language) {
                PastedAnswer::Block(code) | PastedAnswer::Code(code) => {
                    self.step = AskStep::Sent;
                    return Some(code);
                }
                PastedAnswer::Text(_) | PastedAnswer::Nothing => Reply::Text { by, text },
            },
        });
        None
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AskAction {
        let copies = key.code == KeyCode::Char('y') && key.modifiers == KeyModifiers::CONTROL;
        match self.step {
            AskStep::Asking(_) if key.code == KeyCode::Esc => {
                self.step = AskStep::Question;
                AskAction::Stop
            }
            AskStep::Asking(_) => AskAction::Stay,
            _ if key.code == KeyCode::Esc => AskAction::Close,
            AskStep::Question | AskStep::Sent if copies => AskAction::Send(SendTo::Clipboard),
            // It would ask one that the box has not named yet, or copy just before.
            AskStep::Question if key.code == KeyCode::Enter && self.is_looking() => AskAction::Stay,
            AskStep::Question if key.code == KeyCode::Enter => AskAction::Send(self.goes_to()),
            AskStep::Question if key.code == KeyCode::Tab => {
                if let Some(next) = self.next_ai().cloned() {
                    self.named = Some(next);
                    self.is_chosen = true;
                }
                AskAction::Stay
            }
            AskStep::Question => {
                self.question.handle_key(key);
                AskAction::Stay
            }
            AskStep::Waiting(_) => AskAction::Stay,
            AskStep::Sent if key.code == KeyCode::Enter => AskAction::Send(SendTo::Clipboard),
            AskStep::Sent if closes_box(key.code) => AskAction::Close,
            AskStep::Sent => AskAction::Stay,
        }
    }

    /// Nobody is named yet, and one may be found.
    fn is_looking(&self) -> bool {
        self.is_looking && self.named.is_none()
    }

    /// The one that `Tab` names, unless there is no other.
    fn next_ai(&self) -> Option<&AskedAi> {
        let is_named = |ai: &AskedAi| self.named.as_ref() == Some(ai);
        let at = self.found.iter().position(is_named);
        let next = at.map_or(0, |at| (at + 1) % self.found.len());
        self.found.get(next).filter(|ai| !is_named(ai))
    }

    pub fn hints(&self) -> &'static [(&'static str, &'static str)] {
        match self.step {
            AskStep::Question if self.is_looking() => &LOOKING_HINTS,
            AskStep::Question if self.named.is_none() => &QUESTION_HINTS,
            AskStep::Question if self.next_ai().is_none() => &ASK_ONE_HINTS,
            AskStep::Question => &ASK_ONE_OF_HINTS,
            AskStep::Waiting(_) => &WAITING_HINTS,
            AskStep::Asking(_) => &ASKING_HINTS,
            AskStep::Sent => &COPIED_HINTS,
        }
    }

    pub fn modal(&self, with: &AskedWith, width: usize) -> Modal<'static> {
        let modal = |body| Modal {
            title: BOX_TITLE,
            tone: Tone::Info,
            body,
        };
        let body = match self.step {
            AskStep::Sent => copied_lines(with, width),
            AskStep::Question | AskStep::Waiting(_) | AskStep::Asking(_) => {
                let mut body = vec![
                    Line::styled("What do you want to know?", theme::label()),
                    Line::default(),
                ];
                let is_replied = self.takes_text() && self.reply.is_some();
                let rows = match is_replied {
                    true => REPLIED_QUESTION_ROWS,
                    false => QUESTION_ROWS,
                };
                body.extend(self.question_lines(width, rows));
                body.push(Line::default());
                if is_replied {
                    // In the place of what the person has read before.
                    body.extend(self.goal_lines(with, width));
                    body.extend(self.reply_lines(width));
                    return modal(body);
                }
                body.extend(self.goal_lines(with, width));
                if with.has_failed && self.takes_text() && !self.is_looking() {
                    let alone = "Enter alone asks for the correction.";
                    body.extend(paragraph(alone, width, Tone::Warning.style()));
                }
                body.extend(note_lines(with, width));
                body
            }
        };
        modal(body)
    }

    /// Who gets the question, and with what.
    fn goal_lines(&self, with: &AskedWith, width: usize) -> Vec<Line<'static>> {
        if self.takes_text() && self.is_looking() {
            return paragraph(LOOKING, width, theme::hint());
        }
        let ai = self.named.as_ref();
        let ai = ai.map(|ai| safe_text(&format!("{}, {}", ai.name(), ai.place())));
        let ai = ai.unwrap_or_default();
        let told = with.told();
        let goal = match (self.step, self.goes_to()) {
            (AskStep::Asking(seconds), _) => format!("Asking {ai}, {told}… {seconds} s"),
            (AskStep::Waiting(_), SendTo::Ai) => format!("It goes to {ai}, {told}"),
            (AskStep::Waiting(_), SendTo::Clipboard) => format!("It is copied {told}"),
            (_, SendTo::Ai) => format!("Enter asks {ai}, {told}."),
            (_, SendTo::Clipboard) => format!("Enter copies it {told}."),
        };
        let mut lines = paragraph(&goal, width, theme::hint());
        if with.is_cut {
            let cut = match self.takes_text() {
                true => "It has no room for more of them. Ctrl-Y copies all.",
                false => "It has no room for more of them.",
            };
            lines.extend(paragraph(cut, width, Tone::Warning.style()));
        }
        if let (AskStep::Question, Some(next)) = (self.step, self.next_ai()) {
            let next = safe_text(&format!("Tab: {} instead.", next.name()));
            lines.extend(paragraph(&next, width, theme::hint()));
        }
        lines
    }

    /// What the AI said instead of a statement, or what the tool failed with.
    fn reply_lines(&self, width: usize) -> Vec<Line<'static>> {
        let (title, text, rows, style) = match &self.reply {
            None => return Vec::new(),
            Some(Reply::Failure { by, why }) => {
                let title = format!("{by} failed. Ctrl-Y copies the question.");
                (title, why, NOTE_ROWS, Tone::Danger.style())
            }
            Some(Reply::Text { by, text }) => {
                (format!("{by} says:"), text, REPLY_ROWS, theme::plain())
            }
        };
        let mut lines = vec![Line::default()];
        lines.extend(paragraph(&one_line(&title), width, theme::label()));
        let said = text.lines().filter(|line| !line.trim().is_empty());
        let said: Vec<_> = said
            .flat_map(|line| paragraph(&one_line(line), width, style))
            .take(rows + 1)
            .collect();
        let is_cut = said.len() > rows;
        lines.extend(said.into_iter().take(rows));
        if is_cut {
            lines.push(Line::styled("…", style));
        }
        lines
    }

    /// The question over the lines it needs, the ones up to the cursor.
    fn question_lines(&self, width: usize, rows: usize) -> Vec<Line<'static>> {
        let (before, after) = self.question.as_str().split_at(self.question.cursor());
        let text = format!("{before}{CURSOR}{after}");
        let lines: Vec<String> = text
            .split('\n')
            .flat_map(|line| wrap(&safe_text(line), width))
            .collect();
        let at = lines.iter().position(|line| line.contains(CURSOR));
        let first = (at.unwrap_or(0) + 1).saturating_sub(rows);
        let shown = lines.iter().skip(first).take(rows);
        shown
            .map(|line| match line.split_once(CURSOR) {
                Some((before, after)) => Line::from(vec![
                    Span::raw(before.to_owned()),
                    Span::styled(CURSOR, theme::cursor()),
                    Span::raw(after.to_owned()),
                ]),
                None => Line::raw(line.clone()),
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "ask_box_tests.rs"]
mod tests;
