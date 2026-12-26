//! Explorer messages: keys and the results of its effects.

use std::sync::Arc;

use crate::domain::types::{Secret, Timestamp};
use crossterm::event::KeyEvent;

use super::history::HistoryEntry;
use crate::domain::types::api_spec::ApiSpec;
use crate::shell::tui::ask_box::AskNews;
use crate::shell::tui::clicks::ClickTarget;

#[derive(Debug, Clone)]
pub enum ExplorerMessage {
    Key(KeyEvent),
    Clicked(ClickTarget),
    /// A paste, where no input takes its characters.
    Pasted(Secret),
    Resize,
    /// The clock, read by the runtime on every tick.
    Tick(Timestamp),
    /// When the stored OAuth token of the API's source ends, if one is stored.
    TokenRead(Option<Timestamp>),
    /// The description, or why it could not be loaded.
    SpecLoaded(Result<Arc<ApiSpec>, String>),
    /// The API's answer, or why the request failed (with its hint).
    ResponseReceived(Result<ResponseInfo, String>),
    /// The body after `$EDITOR`.
    BodyEdited(Result<String, String>),
    Copied(Result<(), String>),
    /// The jq path `CopyPath` put on the clipboard, or why it could not.
    PathCopied(Result<String, String>),
    /// The lines a jq filter produced on the response body.
    JqApplied(Result<Vec<String>, String>),
    JqPreviewed(Result<Vec<String>, String>),
    /// The API's request history, oldest first.
    HistoryLoaded(Vec<HistoryEntry>),
    /// What came of an [`ExplorerEffect::Ai`](super::effects::ExplorerEffect::Ai).
    Ai(AskNews),
    /// A line for the header, from an effect.
    Notice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseInfo {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub elapsed_ms: u128,
    /// What to do about an answer that refused the key.
    pub hint: Option<String>,
}
