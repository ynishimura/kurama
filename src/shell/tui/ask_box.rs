//! The box that takes a question for an AI: it goes to the clipboard with what
//! the AI has to know, and the answer comes back as a paste. The explorers of
//! tables and of an API share it; what goes with the question is theirs.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::components::line_input::CURSOR;
use super::components::{LineInput, Modal, closes_box, fit, wrap};
use super::theme::{self, Tone};
use crate::domain::functions::ask_prompt::is_prompt;
use crate::domain::functions::pasted_answer::{AnswerLanguage, PastedAnswer, read_answer};
use crate::domain::functions::terminal_text::safe_text;

pub const BOX_TITLE: &str = "Ask an AI";

pub const NO_QUESTION: &str = "type what you want to know first";
pub const PASTED_PROMPT: &str = "that is the question; paste the AI's answer to it";
pub const NO_STATEMENT: &str = "no statement in that paste; nothing is changed";
pub const NO_FILTER: &str = "no filter in that paste; nothing is changed";
pub const PASTED: &str = "pasted; look at it, then Enter runs it";

const QUESTION_HINTS: [(&str, &str); 3] =
    [("type", "question"), ("Enter", "copy"), ("Esc", "cancel")];
const WAITING_HINTS: [(&str, &str); 1] = [("Esc", "cancel")];
const COPIED_HINTS: [(&str, &str); 3] = [
    ("paste", "the answer"),
    ("Enter", "copy again"),
    ("Esc", "close"),
];

/// Lines of the question that are shown, the ones up to the cursor.
const QUESTION_ROWS: usize = 6;
/// Of a note, which can name a file.
const NOTE_ROWS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AskStep {
    #[default]
    Question,
    /// It is copied once what goes with it has been read.
    Waiting,
    /// It is on the clipboard, and the next paste is the answer.
    Copied,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AskBox {
    /// Kept while the box is closed, for a correction.
    pub question: LineInput,
    pub step: AskStep,
}

pub enum AskAction {
    Stay,
    Copy,
    Close,
}

/// What goes with the question.
pub struct AskedWith {
    /// `4 tables, 31 columns, no rows`, or what is being read for it.
    pub contents: Result<String, String>,
    /// What is not in it.
    pub notes: Vec<String>,
    /// `statement` or `filter`.
    pub code: &'static str,
    /// Whether the last one failed.
    pub has_failed: bool,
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

impl AskBox {
    /// Whether there is nothing to ask yet.
    pub fn is_empty(&self) -> bool {
        self.question.as_str().trim().is_empty()
    }

    pub fn takes_text(&self) -> bool {
        self.step == AskStep::Question
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> AskAction {
        match self.step {
            _ if key.code == KeyCode::Esc => AskAction::Close,
            AskStep::Question if key.code == KeyCode::Enter => AskAction::Copy,
            AskStep::Question => {
                self.question.handle_key(key);
                AskAction::Stay
            }
            AskStep::Waiting => AskAction::Stay,
            AskStep::Copied if key.code == KeyCode::Enter => AskAction::Copy,
            AskStep::Copied if closes_box(key.code) => AskAction::Close,
            AskStep::Copied => AskAction::Stay,
        }
    }

    pub fn hints(&self) -> &'static [(&'static str, &'static str)] {
        match self.step {
            AskStep::Question => &QUESTION_HINTS,
            AskStep::Waiting => &WAITING_HINTS,
            AskStep::Copied => &COPIED_HINTS,
        }
    }

    pub fn modal(&self, with: &AskedWith, width: usize) -> Modal<'static> {
        let paragraph = |text: &str, style: Style| {
            let lines = wrap(text, width).into_iter();
            lines.map(move |line| Line::styled(line, style))
        };
        let notes = || {
            let notes = with.notes.iter();
            notes.flat_map(|note| paragraph(&fit(note, NOTE_ROWS * width), Tone::Warning.style()))
        };
        let code = with.code;
        let mut body = Vec::new();
        match self.step {
            AskStep::Copied => {
                let (Ok(contents) | Err(contents)) = &with.contents;
                let copied = format!("Copied with {contents}.");
                body.extend(paragraph(&copied, Tone::Success.style()));
                body.extend(notes());
                body.push(Line::default());
                for step in [
                    "1. Paste it into your AI.",
                    "2. Copy the answer: all of it, or only the code.",
                    "3. Paste it here. Look at it, and Enter runs it.",
                ] {
                    body.extend(paragraph(step, theme::plain()));
                }
            }
            AskStep::Question | AskStep::Waiting => {
                body.push(Line::styled("What do you want to know?", theme::label()));
                body.push(Line::default());
                body.extend(self.question_lines(width));
                body.push(Line::default());
                if with.has_failed {
                    let failed = format!(
                        "The {code} that failed goes with it, and its error: \
                         Enter alone asks for the correction."
                    );
                    body.extend(paragraph(&failed, Tone::Warning.style()));
                }
                let then = match (&with.contents, self.step) {
                    (Err(reading), AskStep::Waiting) => {
                        format!("It is copied as soon as this is done: {reading}")
                    }
                    (Err(reading), _) => {
                        format!("Enter copies it, after {reading}")
                    }
                    (Ok(contents), _) => {
                        format!("Enter copies it with {contents}.")
                    }
                };
                body.extend(paragraph(&then, theme::hint()));
                body.extend(notes());
            }
        }
        Modal {
            title: BOX_TITLE,
            tone: Tone::Info,
            body,
        }
    }

    /// The question over the lines it needs, the ones up to the cursor.
    fn question_lines(&self, width: usize) -> Vec<Line<'static>> {
        let (before, after) = self.question.as_str().split_at(self.question.cursor());
        let text = format!("{before}{CURSOR}{after}");
        let lines: Vec<String> = text
            .split('\n')
            .flat_map(|line| wrap(&safe_text(line), width))
            .collect();
        let at = lines.iter().position(|line| line.contains(CURSOR));
        let first = (at.unwrap_or(0) + 1).saturating_sub(QUESTION_ROWS);
        let shown = lines.iter().skip(first).take(QUESTION_ROWS);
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
mod tests {
    use super::*;

    /// The line that is typed stays, and what a paste has of a terminal is seen.
    #[test]
    fn ask_box_shows_the_end_of_a_long_question() {
        let question = format!("one\n{}\u{1b}[2J", "二".repeat(200));
        let asked = AskBox {
            question: question.into(),
            step: AskStep::Question,
        };
        let lines = asked.question_lines(54);
        assert_eq!(lines.len(), QUESTION_ROWS);
        let last = lines[QUESTION_ROWS - 1].to_string();
        assert!(last.ends_with(&format!("\\u001b[2J{CURSOR}")), "{last}");
        assert!(lines.iter().all(|line| line.width() <= 54));
    }

    /// `q` is a letter of the question, and closes the box after the copy.
    #[test]
    fn ask_box_closes_by_q_only_after_the_copy() {
        for (step, closes) in [(AskStep::Question, false), (AskStep::Copied, true)] {
            let mut asked = AskBox {
                step,
                ..AskBox::default()
            };
            let action = asked.handle_key(KeyCode::Char('q').into());
            assert_eq!(matches!(action, AskAction::Close), closes);
            assert_eq!(asked.question.as_str(), if closes { "" } else { "q" });
        }
    }
}
