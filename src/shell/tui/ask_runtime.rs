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

    /// What has come: that another second went by, or the AIs and the answer. The
    /// answer has its own event, as an `Esc` that was pressed before it comes first.
    pub fn news(&mut self, event: &Event) -> Vec<AskNews> {
        match event {
            Event::Tick => {
                let waited = self.asking.as_mut().and_then(Asking::next_second);
                waited.into_iter().collect()
            }
            Event::Answered => {
                let found = self.looking.as_mut().and_then(RequestThread::answer);
                self.looking.take_if(|_| found.is_some());
                let answer = self.asking.as_mut();
                let answer = answer.and_then(|asking| asking.request.answer());
                self.asking.take_if(|_| answer.is_some());
                found.into_iter().chain(answer).collect()
            }
            _ => Vec::new(),
        }
    }
}

impl Asking {
    fn next_second(&mut self) -> Option<AskNews> {
        let seconds = self.started.elapsed().as_secs();
        let is_new = std::mem::replace(&mut self.shown, seconds) != seconds;
        is_new.then_some(AskNews::Waited(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::asked_ai::AskedAi;

    /// An `Esc` can wait between the tick and the event of the answer.
    #[tokio::test(flavor = "multi_thread")]
    async fn ask_ai_an_answer_comes_with_its_own_event() {
        let mut runtime = AskRuntime::new(&TuiConfig::default());
        let (waker, events) = mpsc::channel();
        let ai = AskedAi::Command(vec!["cat".into()]);
        let prompt = "SELECT 1".to_owned();
        runtime.execute(AskEffect::Send { ai, prompt }, waker);
        assert!(matches!(events.recv(), Ok(Event::Answered)));
        let is_answer = |news: &AskNews| matches!(news, AskNews::Answered(_));
        assert!(!runtime.news(&Event::Tick).iter().any(is_answer));
        let answer = AskNews::Answered(Ok("SELECT 1".into()));
        assert_eq!(runtime.news(&Event::Answered), [answer]);
        assert_eq!(runtime.news(&Event::Answered), []);
    }
}
