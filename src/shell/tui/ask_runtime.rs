//! Runs what the box of a question asks for beside the event loop of an explorer: looks for the AIs, and gives one of them the prompt.

use std::sync::mpsc;
use std::time::Instant;

use super::ask_box::{AskEffect, AskNews};
use super::event::Event;
use super::request_thread::RequestThread;
use crate::adapters::ask_ai::{ask_ai, find_ais};
use crate::adapters::config::tui::{AskConfig, TuiConfig};

pub struct AskRuntime {
    config: Option<AskConfig>,
    looking: Option<RequestThread<AskNews>>,
    /// Dropping it stops the AI.
    asking: Option<Asking>,
}

struct Asking {
    request: RequestThread<AskNews>,
    started: Instant,
    /// The seconds that the box shows.
    shown: u64,
}

impl AskRuntime {
    pub fn new(config: &TuiConfig) -> Self {
        Self {
            config: config.ask.clone(),
            looking: None,
            asking: None,
        }
    }

    pub fn execute(&mut self, effect: AskEffect, waker: mpsc::Sender<Event>) {
        match effect {
            AskEffect::Find => {
                let config = self.config.clone();
                let looking = async move { AskNews::Found(find_ais(config.as_ref()).await) };
                self.looking = Some(RequestThread::start(looking, waker));
            }
            AskEffect::Send { ai, prompt } => {
                let asking = async move { AskNews::Answered(ask_ai(&ai, &prompt).await) };
                self.asking = Some(Asking {
                    request: RequestThread::start(asking, waker),
                    started: Instant::now(),
                    shown: 0,
                });
            }
            AskEffect::Stop => self.asking = None,
        }
    }

    /// What has come: the AIs, the answer, or that another second went by without
    /// one. A key comes first where it was pressed first, an `Esc` too.
    pub fn news(&mut self, event: &Event) -> Vec<AskNews> {
        if !matches!(event, Event::Tick | Event::Answered) {
            return Vec::new();
        }
        let found = self.looking.as_mut().and_then(RequestThread::answer);
        self.looking.take_if(|_| found.is_some());
        let answer = self.asking.as_mut().and_then(|asking| {
            let seconds = asking.started.elapsed().as_secs();
            let is_new = std::mem::replace(&mut asking.shown, seconds) != seconds;
            let waited = is_new.then_some(AskNews::Waited(seconds));
            asking.request.answer().or(waited)
        });
        let is_answered = matches!(answer, Some(AskNews::Answered(_)));
        self.asking.take_if(|_| is_answered);
        found.into_iter().chain(answer).collect()
    }
}
