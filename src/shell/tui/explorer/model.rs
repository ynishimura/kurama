//! The explorer's model: the operation list with its search and selection,
//! the form of one operation and the result of a call, and what the view
//! reads off them. No I/O, no clock.

use crate::domain::types::Timestamp;
use std::sync::Arc;

use unicode_width::UnicodeWidthStr;

use super::ask::{AskModal, reason};
use super::history::{HistoryEntry, HistoryModal};
use super::jq_input::JqInputModel;
use super::json_tree::TreeState;
use crate::domain::functions::api_request::reason_phrase;
use crate::domain::functions::operation_command::{ApiArgument, cli_command, example_body};
use crate::domain::functions::operation_lookup::search_operation_indices;
use crate::domain::functions::operation_request::name_values;
use crate::domain::functions::terminal_text::safe_text;
use crate::domain::types::ApiHeaders;
use crate::domain::types::api_spec::{ApiSpec, Operation};
use crate::domain::types::base_url::BaseUrl;
use crate::shell::tui::ask_box::AskBox;
use crate::shell::tui::components::LineInput;

/// What the explorer knows about the `[api.*]` profile or the description
/// file it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiSummary {
    pub name: String,
    pub base_url: BaseUrl,
    pub auth: Option<String>,
    pub aws_profile: Option<String>,
    /// `[api.*] headers`, sent with every request over the operation's own.
    pub headers: ApiHeaders,
}

impl ApiSummary {
    /// What names it in a copied command.
    pub fn argument(&self) -> ApiArgument<'_> {
        ApiArgument {
            name: &self.name,
            base_url: self.base_url.option(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExplorerModel {
    pub api: ApiSummary,
    /// `None` until loaded (or after a failed load).
    pub spec: Option<Arc<ApiSpec>>,
    pub loading: bool,
    /// Indices into `spec.operations` that match the search.
    pub filtered: Vec<usize>,
    /// Index into `filtered`.
    pub selected: usize,
    /// See `layout::first_shown`.
    pub first: usize,
    pub search_query: LineInput,
    pub searching: bool,
    pub screen: Screen,
    pub modal: Option<ExplorerModal>,
    /// The question to an AI, also while its box is closed.
    pub ask: AskBox,
    /// One line in the header until the next key.
    pub notice: Option<String>,
    pub should_exit: bool,
    pub jq_history: Vec<String>,
    /// The request history of this API as read at start, oldest first, plus
    /// what was sent or saved since. A description file has only the latter.
    pub history: Vec<HistoryEntry>,
    /// The form to open once the description is loaded (from the home
    /// screen's palette).
    pub start: Option<HistoryEntry>,
    /// The clock as of the last tick, for the time the token has left.
    pub now: Timestamp,
    /// When the stored token of the API's OAuth source ends.
    pub token_expires_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Screen {
    List,
    Form(FormModel),
    Result(Box<ResultModel>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerModal {
    Help,
    Error(String),
    /// The request that was sent, until the API answers.
    Sending {
        /// Its method and URL.
        request: String,
        started: Timestamp,
    },
    /// The filter being typed.
    JqInput(JqInputModel),
    /// `ExplorerModel::ask`, with what goes with it.
    Ask(AskModal),
    /// Sent requests and favorites.
    History(HistoryModal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormModel {
    /// Index into `spec.operations`.
    pub operation: usize,
    /// One value per parameter, in the operation's order.
    pub values: Vec<LineInput>,
    /// `values.len()` is the body row.
    pub focus: usize,
    /// The request body text; `None` when the operation takes none.
    pub body: Option<String>,
    /// The last refused input.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResultModel {
    /// The form to go back to.
    pub form: FormModel,
    /// The values sent, each with the place of its parameter.
    pub values: Vec<(usize, String)>,
    pub body_sent: Option<String>,
    pub status: u16,
    /// What to do about it, over the body.
    pub hint: Option<String>,
    pub elapsed_ms: u128,
    pub headers: Vec<(String, String)>,
    pub raw_body: Arc<[u8]>,
    pub parsed_body: Option<Arc<serde_json::Value>>,
    /// The lines of the body, pretty-printed when it is JSON, as received
    /// otherwise.
    pub body: Vec<String>,
    pub show_headers: bool,
    pub scroll: usize,
    pub jq: Option<String>,
    pub jq_output: Option<Result<Vec<String>, String>>,
    /// The body as a JSON tree (`t`); `None` shows the text.
    pub tree: Option<TreeState>,
}

impl ResultModel {
    /// The box to type `filter` in.
    pub fn filter_box(&self, filter: String) -> JqInputModel {
        JqInputModel::new(filter, self.parsed_body.as_deref(), self.raw_body.len())
    }
}

impl ExplorerModel {
    pub fn new(api: ApiSummary) -> Self {
        Self {
            api,
            spec: None,
            loading: true,
            filtered: Vec::new(),
            selected: 0,
            first: 0,
            search_query: LineInput::default(),
            searching: false,
            screen: Screen::List,
            modal: None,
            ask: AskBox::default(),
            notice: None,
            should_exit: false,
            jq_history: Vec::new(),
            history: Vec::new(),
            start: None,
            now: Timestamp::UNIX_EPOCH,
            token_expires_at: None,
        }
    }

    pub fn operation(&self, index: usize) -> Option<&Operation> {
        self.spec.as_ref()?.operations.get(index)
    }

    /// Whether a filter was applied and its lines are not there yet.
    pub fn waits_for_a_filter(&self) -> bool {
        matches!(&self.screen, Screen::Result(result)
            if result.jq.is_some() && result.jq_output.is_none())
    }

    /// Where the requests go; `None` for a description file that names no
    /// server, opened without `--base-url`.
    pub fn base_url(&self) -> Option<&str> {
        self.api.base_url.resolve(self.spec.as_deref())
    }

    /// Whether something on screen moves with the clock alone.
    pub fn shows_time(&self) -> bool {
        self.token_expires_at.is_some() || matches!(self.modal, Some(ExplorerModal::Sending { .. }))
    }

    /// Whether an input is open.
    pub fn takes_text(&self) -> bool {
        match (&self.modal, &self.screen) {
            (Some(modal), _) => match modal {
                ExplorerModal::JqInput(_) => true,
                ExplorerModal::Ask(_) => self.ask.takes_text(),
                ExplorerModal::History(history) => history.naming.is_some(),
                ExplorerModal::Help | ExplorerModal::Error(_) | ExplorerModal::Sending { .. } => {
                    false
                }
            },
            (None, Screen::List) => self.searching,
            // The body, below the values, has an editor of its own.
            (None, Screen::Form(form)) => form.focus < form.values.len(),
            (None, Screen::Result(_)) => false,
        }
    }

    /// The operation under the cursor of the list.
    pub fn selected_operation(&self) -> Option<&Operation> {
        self.operation(*self.filtered.get(self.selected)?)
    }

    pub(super) fn apply_search(&mut self) {
        self.filtered = self
            .spec
            .as_ref()
            .map(|spec| search_operation_indices(spec, self.search_query.as_str()))
            .unwrap_or_default();
        self.selected = 0;
    }
}

/// The empty form of an operation: no values, and the body of `example_body`
/// (any other is typed in the editor).
pub fn new_form(index: usize, operation: &Operation) -> FormModel {
    FormModel {
        operation: index,
        values: vec![LineInput::default(); operation.parameters.len()],
        focus: 0,
        body: operation.request_body.as_ref().map(|body| {
            example_body(body)
                .and_then(|json| serde_json::to_string_pretty(&json).ok())
                .unwrap_or_default()
        }),
        error: None,
    }
}

/// The non-empty values of a form, each with the place of its parameter.
pub fn form_values(form: &FormModel) -> Vec<(usize, String)> {
    form.values
        .iter()
        .enumerate()
        .filter(|(_, value)| !value.is_empty())
        .map(|(index, value)| (index, value.as_str().to_owned()))
        .collect()
}

/// The lines the result pane shows. First the few over the answer: what to do
/// about a refused key, the headers when asked for, or how the jq filter
/// stands. Then the lines of its output, or of the body: an answer may have
/// millions, so they are neither copied nor walked.
pub fn result_lines(result: &ResultModel) -> (Vec<String>, &[String]) {
    let mut head = Vec::new();
    if let Some(hint) = &result.hint {
        head.push(format!("hint: {hint}"));
        head.push(String::new());
    }
    if result.show_headers {
        let headers = result.headers.iter();
        head.extend(headers.map(|(name, value)| format!("{name}: {value}")));
        head.push(String::new());
    }
    let lines: &[String] = match (&result.jq_output, &result.jq) {
        (Some(Ok(output)), _) => output,
        (Some(Err(error)), _) => {
            let filter = result.jq.as_deref().unwrap_or_default();
            head.push(format!("jq: {}", reason(filter, error)));
            &[]
        }
        // A filter with no output yet is still running.
        (None, Some(filter)) => {
            head.push(format!("jq: running {}…", one_line(filter)));
            &[]
        }
        (None, None) => &result.body,
    };
    (head, lines)
}

/// The lines of a text as the screen shows them, a tab as the blanks up to the
/// next column that 8 divides.
pub(super) fn text_lines(text: &str) -> impl Iterator<Item = String> {
    text.lines().map(|line| {
        let mut shown = String::new();
        let mut parts = line.split('\t').map(safe_text).peekable();
        while let Some(part) = parts.next() {
            shown.push_str(&part);
            if parts.peek().is_some() {
                // What is before the part ends at such a column.
                shown.extend(std::iter::repeat_n(' ', 8 - part.width() % 8));
            }
        }
        shown
    })
}

/// A filter of several lines, where there is one for it: without the comments
/// that an AI writes over it, which would leave no room for the filter.
pub(super) fn one_line(filter: &str) -> String {
    let lines = filter
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'));
    let words = lines.flat_map(str::split_whitespace);
    words.collect::<Vec<_>>().join(" ")
}

/// The lines of the outputs of a filter: one that is empty is a line too.
pub(super) fn output_lines(outputs: &[String]) -> Vec<String> {
    let shown = |output: &String| match output.is_empty() {
        true => vec![String::new()],
        false => text_lines(output).collect(),
    };
    outputs.iter().flat_map(shown).collect()
}

/// The body text a form sends and copies: `None` when there is none or it
/// was emptied in the editor.
pub(super) fn form_body(form: &FormModel) -> Option<&str> {
    form.body.as_deref().filter(|text| !text.is_empty())
}

/// The CLI command that makes the call of `values`, or why there is none.
pub(super) fn command_of(
    api: ApiArgument<'_>,
    operation: &Operation,
    values: &[(usize, String)],
    body: Option<&str>,
    jq: Option<&str>,
) -> Result<String, String> {
    let params = name_values(operation, values).map_err(|name| {
        format!("no command makes this call: -P {name} is for the other {name} first")
    })?;
    Ok(cli_command(api, operation, &params, body, jq))
}

/// The CLI command that repeats the result's call.
pub fn result_command<'a>(
    api: impl Into<ApiArgument<'a>>,
    operation: &Operation,
    result: &ResultModel,
) -> Result<String, String> {
    command_of(
        api.into(),
        operation,
        &result.values,
        result.body_sent.as_deref(),
        result.jq.as_deref(),
    )
}

/// The reason phrase for the result title.
pub fn status_text(status: u16) -> String {
    let reason = reason_phrase(status);
    if reason.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status} {reason}")
    }
}
