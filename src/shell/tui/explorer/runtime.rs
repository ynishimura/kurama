//! The explorer's event loop and effects: load the description, send the
//! request through `ApiRuntime`, run `$EDITOR`, the clipboard, the browser
//! and jq. Draws once after every message, and a tick only while a time is on
//! screen. The description, a request and an applied jq filter are waited for
//! beside the loop, so keys still act meanwhile.

use std::collections::VecDeque;
use std::time::Instant;

use super::effects::ExplorerEffect;
use super::messages::{ExplorerMessage, ResponseInfo};
use super::model::{ApiSummary, ExplorerModal, ExplorerModel};
use super::update::update;
use crate::adapters::browser::open_url;
use crate::adapters::clipboard::copy_to_clipboard;
use crate::adapters::config::ApiProfile;
use crate::adapters::editor::edit_text;
use crate::adapters::error::CoreError;
use crate::adapters::jq_process::RunningFilter;
use crate::adapters::request_history::{append_history, history_file, read_history};
use crate::domain::types::RequestAuth;
use crate::domain::types::request_history::HistoryEntry;
use crate::shell::api_runtime::ApiRuntime;
use crate::shell::cli::commands::api_spec::print_warnings;
use crate::shell::spec_loader::load_spec_verbose;
use crate::shell::tui::ask_runtime::AskRuntime;
use crate::shell::tui::event::{Event, EventHandler};
use crate::shell::tui::failure::describe;
use crate::shell::tui::layout::MAX_JQ_PREVIEW_ROWS;
use crate::shell::tui::request_thread::RequestThread;
use crate::shell::tui::session::TuiApplication;
use crate::shell::tui::terminal::Terminal;

pub struct ExplorerRuntime {
    model: ExplorerModel,
    api: ApiProfile,
    runtime: ApiRuntime,
    verbose: bool,
    /// The description or the answer the model waits for.
    request: Option<RequestThread<ExplorerMessage>>,
    /// Each runs beside the loop and ends when the next one takes its place.
    applied: Option<RunningFilter>,
    preview: Option<RunningFilter>,
    ai: AskRuntime,
}

impl ExplorerRuntime {
    pub fn new(api: ApiProfile, runtime: ApiRuntime, verbose: bool) -> Self {
        let mut model = ExplorerModel::new(ApiSummary {
            name: api.name.clone(),
            base_url: api.base_url.clone(),
            auth: api.auth.clone(),
            aws_profile: api.aws_profile.clone(),
            headers: api.headers.clone(),
        });
        // The first frame already counts from now, not from the first tick.
        model.now = crate::adapters::clock::now();
        Self {
            ai: AskRuntime::new(runtime.tui_config()),
            model,
            api,
            runtime,
            verbose,
            request: None,
            applied: None,
            preview: None,
        }
    }

    /// Open the form of `start` once the description is loaded.
    pub fn open_on(&mut self, start: Option<HistoryEntry>) {
        self.model.start = start;
    }

    /// Apply a message, draw, run its effects and go on with the messages they
    /// answer with.
    pub async fn handle(
        &mut self,
        message: ExplorerMessage,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        let mut queue = VecDeque::from([message]);
        while let Some(message) = queue.pop_front() {
            let effects = update(&mut self.model, message);
            // Show the new state before its effects run, so the Sending
            // modal is on screen while the API answers.
            self.draw(terminal)?;
            for effect in effects {
                if let Some(next) = self.execute(effect, terminal, events).await? {
                    queue.push_back(next);
                }
            }
        }
        if !matches!(self.model.modal, Some(ExplorerModal::JqInput(_))) {
            self.preview = None;
        }
        if !self.model.waits_for_a_filter() {
            self.applied = None;
        }
        Ok(())
    }

    async fn run_effects(
        &mut self,
        effects: Vec<ExplorerEffect>,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        for effect in effects {
            if let Some(message) = self.execute(effect, terminal, events).await? {
                self.handle(message, terminal, events).await?;
            }
        }
        Ok(())
    }

    /// Run one effect; the message it answers with, if any.
    async fn execute(
        &mut self,
        effect: ExplorerEffect,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<Option<ExplorerMessage>, CoreError> {
        let message = match effect {
            ExplorerEffect::LoadSpec => {
                let (runtime, api, verbose) =
                    (self.runtime.clone(), self.api.clone(), self.verbose);
                let loading = async move {
                    let loaded = load_spec_verbose(
                        &runtime,
                        &api,
                        false,
                        "the explorer",
                        crate::shell::spec_loader::SpecAccess::WithCredential,
                        verbose,
                    )
                    .await;
                    ExplorerMessage::SpecLoaded(
                        loaded
                            .map(|loaded| {
                                // Held while the TUI owns the terminal: printed after exit.
                                print_warnings(&loaded.spec);
                                loaded.spec
                            })
                            .map_err(|error| describe(&error)),
                    )
                };
                self.request = Some(RequestThread::start(loading, events.waker()));
                return Ok(None);
            }
            ExplorerEffect::ReadTokenExpiry => {
                ExplorerMessage::TokenRead(token_expiry(&self.runtime, &self.api).await)
            }
            ExplorerEffect::SendRequest(request) => {
                let (runtime, api) = (self.runtime.clone(), self.api.clone());
                let sending = async move {
                    let started = Instant::now();
                    let answer = runtime.call(&api, request).await;
                    ExplorerMessage::ResponseReceived(
                        answer
                            .map(|response| ResponseInfo {
                                hint: runtime
                                    .refused_key(&api, response.status)
                                    .map(|refused| refused.hint()),
                                status: response.status,
                                headers: response.headers,
                                body: response.body,
                                elapsed_ms: started.elapsed().as_millis(),
                            })
                            .map_err(|error| describe(&error)),
                    )
                };
                self.request = Some(RequestThread::start(sending, events.waker()));
                return Ok(None);
            }
            ExplorerEffect::StopRequest => {
                self.request = None;
                return Ok(None);
            }
            ExplorerEffect::EditBody { text, suffix } => {
                // The editor owns the terminal and stdin meanwhile.
                terminal.suspend()?;
                let edited = edit_text(&text, suffix);
                let resumed = terminal.resume();
                resumed?;
                ExplorerMessage::BodyEdited(edited.map_err(|error| error.to_string()))
            }
            ExplorerEffect::CopyToClipboard { text } => {
                ExplorerMessage::Copied(copy_to_clipboard(&text).map_err(|error| error.to_string()))
            }
            ExplorerEffect::CopyPath { path } => ExplorerMessage::PathCopied(
                copy_to_clipboard(&path)
                    .map(|()| path)
                    .map_err(|error| error.to_string()),
            ),
            ExplorerEffect::OpenBrowser { url } => ExplorerMessage::Notice(match open_url(&url) {
                Ok(()) => format!("opened {url}"),
                Err(error) => format!("browser: {error}"),
            }),
            ExplorerEffect::ApplyJq { filter, body } => {
                let waker = events.waker();
                let done = move || drop(waker.send(Event::Answered));
                match RunningFilter::start(filter, body, done) {
                    Ok(running) => self.applied = Some(running),
                    Err(error) => return Ok(Some(ExplorerMessage::JqApplied(Err(error)))),
                }
                return Ok(None);
            }
            ExplorerEffect::PreviewJq { filter, body } => {
                let waker = events.waker();
                let done = move || drop(waker.send(Event::Answered));
                match RunningFilter::start_preview(filter, body, MAX_JQ_PREVIEW_ROWS + 1, done) {
                    Ok(running) => self.preview = Some(running),
                    Err(error) => return Ok(Some(ExplorerMessage::JqPreviewed(Err(error)))),
                }
                return Ok(None);
            }
            ExplorerEffect::LoadHistory => {
                match history_file(&self.api.name).and_then(|path| Ok(read_history(&path)?)) {
                    Ok(entries) => ExplorerMessage::HistoryLoaded(entries),
                    Err(error) => ExplorerMessage::Notice(format!("history: {error}")),
                }
            }
            ExplorerEffect::AppendHistory(entry) => {
                match history_file(&self.api.name)
                    .and_then(|path| Ok(append_history(&path, &entry)?))
                {
                    Ok(()) => return Ok(None),
                    Err(error) => ExplorerMessage::Notice(format!("history: {error}")),
                }
            }
            ExplorerEffect::Ai(effect) => {
                self.ai.execute(effect, events.waker());
                return Ok(None);
            }
            ExplorerEffect::Exit => return Ok(None),
        };
        Ok(Some(message))
    }
}

#[async_trait::async_trait]
impl TuiApplication for ExplorerRuntime {
    fn should_exit(&self) -> bool {
        self.model.should_exit
    }

    fn types_pastes(&self) -> bool {
        // The filter takes the whole of an answer.
        self.model.takes_text() && !matches!(self.model.modal, Some(ExplorerModal::JqInput(_)))
    }

    fn draw(&self, terminal: &mut Terminal) -> Result<(), CoreError> {
        terminal.draw(|frame| super::view::render(frame, &self.model))
    }

    async fn initialize(
        &mut self,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        self.run_effects(vec![ExplorerEffect::LoadSpec], terminal, events)
            .await
    }

    async fn handle_event(
        &mut self,
        event: Event,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError> {
        if let Some(outcome) = self.applied.as_mut().and_then(RunningFilter::poll) {
            self.applied = None;
            self.handle(ExplorerMessage::JqApplied(outcome), terminal, events)
                .await?;
        }
        if let Some(outcome) = self.preview.as_mut().and_then(RunningFilter::poll) {
            self.preview = None;
            self.handle(ExplorerMessage::JqPreviewed(outcome), terminal, events)
                .await?;
        }
        for news in self.ai.news(&event) {
            self.handle(ExplorerMessage::Ai(news), terminal, events)
                .await?;
        }
        let message = match event {
            Event::Key(key) => ExplorerMessage::Key(key),
            Event::Mouse(mouse) => match terminal.target_of(mouse) {
                Some(target) => ExplorerMessage::Clicked(target),
                None => return Ok(()),
            },
            Event::Paste(text) => ExplorerMessage::Pasted(text),
            Event::Resize => ExplorerMessage::Resize,
            // Only its own event leads to the answer: what was queued before
            // it, an `Esc` too, comes first.
            Event::Answered
                if let Some(answer) = self.request.as_mut().and_then(RequestThread::answer) =>
            {
                self.request = None;
                answer
            }
            Event::Tick | Event::Answered => {
                let tick = ExplorerMessage::Tick(crate::adapters::clock::now());
                update(&mut self.model, tick);
                return match self.model.shows_time() {
                    true => self.draw(terminal),
                    false => Ok(()),
                };
            }
        };
        self.handle(message, terminal, events).await
    }
}

/// When the stored token of the API's OAuth source ends. A token that
/// cannot be read, or that was issued under another configuration of the
/// source and so will not be sent, shows no time: the header is not where
/// that is reported, the call that needs the token is.
async fn token_expiry(
    runtime: &ApiRuntime,
    api: &ApiProfile,
) -> Option<crate::domain::types::Timestamp> {
    let Ok(Some(RequestAuth::OAuth(client))) = runtime.auth_source(api) else {
        return None;
    };
    runtime
        .token_store
        .load(&client.name)
        .await
        .ok()
        .flatten()
        .filter(|token| token.is_issued_under(&client.binding()))?
        .expires_at
}
