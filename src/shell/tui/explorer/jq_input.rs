//! jq editing modes: completion, response-shaped examples and session history.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::Value;

use crate::domain::functions::jq_completion::{self, Candidate, Example};
use crate::domain::types::json_shape::JsonShape;
use crate::shell::tui::components::LineInput;

pub const PREVIEW_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    Pending,
    /// The filter was changed since, and its own output is still to come.
    OfLastFilter(Vec<String>),
    Output(Result<Vec<String>, String>),
    Unavailable(&'static str),
}

/// The list under the filter. Completion and examples are alternatives --
/// the view shows one or neither -- so they are one value. Closing the list
/// is then a single assignment: the two fields it replaces could go out of
/// step, and typing cleared only the candidates, so Enter afterwards still
/// took the highlighted example and threw away what had just been typed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum JqPanel {
    #[default]
    None,
    Candidates {
        items: Vec<Candidate>,
        selected: usize,
        /// See `layout::first_shown`.
        first: usize,
    },
    Examples {
        items: Vec<Example>,
        selected: usize,
        first: usize,
    },
}

impl JqPanel {
    pub fn choice_count(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Candidates { items, .. } => items.len(),
            Self::Examples { items, .. } => items.len(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.choice_count() > 0
    }

    /// Select a choice that is on screen, with the choice `top` above it.
    pub fn select(&mut self, index: usize, top: usize) {
        if let Some((selected, first)) = self.position_mut() {
            (*selected, *first) = (index, top);
        }
    }

    /// See `layout::first_shown`.
    pub fn follow_selection(&mut self) {
        if let Some((selected, first)) = self.position_mut() {
            *first = (*first).min(*selected);
        }
    }

    /// The selected choice, and the first one shown.
    fn position_mut(&mut self) -> Option<(&mut usize, &mut usize)> {
        match self {
            Self::None => None,
            Self::Candidates {
                selected, first, ..
            }
            | Self::Examples {
                selected, first, ..
            } => Some((selected, first)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JqInputModel {
    pub input: LineInput,
    pub panel: JqPanel,
    pub preview: Preview,
    shape: Arc<JsonShape>,
    history_index: Option<usize>,
    draft: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputAction {
    Stay,
    Changed,
    Close,
    Apply(String),
}

impl JqInputModel {
    /// `body` is the response of `bytes`, where it is JSON.
    pub fn new(filter: String, body: Option<&Value>, bytes: usize) -> Self {
        Self {
            input: filter.into(),
            panel: JqPanel::None,
            preview: if bytes > PREVIEW_LIMIT {
                Preview::Unavailable("Preview disabled: response exceeds 1 MiB.")
            } else if body.is_none() {
                Preview::Unavailable("Preview unavailable: response is not JSON.")
            } else {
                Preview::Pending
            },
            shape: Arc::new(if bytes > PREVIEW_LIMIT {
                JsonShape::Unknown
            } else {
                body.map_or(JsonShape::Unknown, JsonShape::from_value)
            }),
            history_index: None,
            draft: String::new(),
        }
    }

    pub fn as_str(&self) -> &str {
        self.input.as_str()
    }

    pub fn preview_filter(&self) -> Option<String> {
        if matches!(self.preview, Preview::Unavailable(_)) {
            return None;
        }
        let filter = self.as_str().trim();
        Some(if filter.is_empty() {
            ".".into()
        } else {
            filter.into()
        })
    }

    pub fn handle_key(&mut self, key: KeyEvent, history: &[String]) -> InputAction {
        match key.code {
            KeyCode::Esc if self.panel.is_open() => self.panel = JqPanel::None,
            KeyCode::Esc => return InputAction::Close,
            KeyCode::Tab => {
                if let JqPanel::Candidates {
                    items, selected, ..
                } = &mut self.panel
                {
                    *selected = (*selected + 1) % items.len();
                } else {
                    let items =
                        jq_completion::complete(&self.shape, self.as_str(), self.input.cursor())
                            .candidates;
                    if items.len() == 1 {
                        let only = items.into_iter().next().expect("one candidate");
                        return self.insert(&only);
                    }
                    self.panel = if items.is_empty() {
                        JqPanel::None
                    } else {
                        JqPanel::Candidates {
                            items,
                            selected: 0,
                            first: 0,
                        }
                    };
                }
            }
            KeyCode::F(1) => {
                self.panel = JqPanel::Examples {
                    items: jq_completion::examples(&self.shape),
                    selected: 0,
                    first: 0,
                };
            }
            KeyCode::Up | KeyCode::Down if self.panel.is_open() => {
                let count = self.panel.choice_count();
                if let Some((selected, _)) = self.panel.position_mut() {
                    *selected = move_selection(*selected, count, key.code);
                }
            }
            KeyCode::Enter => match std::mem::take(&mut self.panel) {
                JqPanel::None => return InputAction::Apply(self.as_str().trim().into()),
                JqPanel::Candidates {
                    items, selected, ..
                } => return self.insert(&items[selected]),
                JqPanel::Examples {
                    items, selected, ..
                } => {
                    let filter = items[selected].filter.clone();
                    let end = filter.len();
                    self.input.replace(filter, end);
                    return self.changed();
                }
            },
            KeyCode::Up | KeyCode::Down => {
                // From the first line and the last one it goes on to the others.
                let cursor = self.input.cursor();
                self.input.handle_key(key);
                if cursor == self.input.cursor() {
                    return self.recall(history, key.code);
                }
            }
            _ => {
                let cursor = self.input.cursor();
                let changed = self.input.handle_key(key);
                if changed || cursor != self.input.cursor() {
                    // One assignment, so neither list can survive an edit.
                    self.panel = JqPanel::None;
                }
                if changed {
                    return self.changed();
                }
            }
        }
        InputAction::Stay
    }

    /// Edit the filter with a paste, which closes the lists.
    pub fn paste(&mut self, edit: impl FnOnce(&mut LineInput)) {
        edit(&mut self.input);
        self.panel = JqPanel::None;
        self.changed();
    }

    fn insert(&mut self, candidate: &Candidate) -> InputAction {
        let (text, cursor) = jq_completion::apply(self.as_str(), self.input.cursor(), candidate);
        self.input.set(text, cursor);
        self.panel = JqPanel::None;
        self.changed()
    }

    fn changed(&mut self) -> InputAction {
        self.history_index = None;
        self.preview = match std::mem::replace(&mut self.preview, Preview::Pending) {
            // The panel does not jump with each key.
            Preview::Output(Ok(lines)) => Preview::OfLastFilter(lines),
            Preview::Output(Err(_)) => Preview::Pending,
            other => other,
        };
        InputAction::Changed
    }

    fn recall(&mut self, history: &[String], code: KeyCode) -> InputAction {
        if history.is_empty() {
            return InputAction::Stay;
        }
        let index = match (code, self.history_index) {
            (KeyCode::Up, None) => {
                self.draft = self.as_str().into();
                Some(history.len() - 1)
            }
            (KeyCode::Up, Some(index)) => Some(index.saturating_sub(1)),
            (KeyCode::Down, Some(index)) if index + 1 < history.len() => Some(index + 1),
            (KeyCode::Down, Some(_)) => None,
            _ => return InputAction::Stay,
        };
        let text = index.map_or_else(|| self.draft.clone(), |index| history[index].clone());
        let end = text.len();
        self.input.set(text, end);
        let action = self.changed();
        self.history_index = index;
        action
    }
}

#[cfg(test)]
#[path = "jq_input_tests.rs"]
mod tests;

fn move_selection(current: usize, length: usize, code: KeyCode) -> usize {
    if code == KeyCode::Up {
        current.saturating_sub(1)
    } else {
        (current + 1).min(length - 1)
    }
}
