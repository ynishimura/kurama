//! Runs one request beside the event loop, on a thread of its own: reading
//! the keys from 1Password blocks its thread until a person approves, and
//! the screen has to keep drawing, stopping and quitting meanwhile.

use std::sync::mpsc;

use tokio::sync::oneshot;

use super::messages::TuiMessage;
use crate::shell::tui::event::Event;

/// A request that is running. Dropping it stops the request at its next
/// await, and an answer that comes anyway has nowhere to go.
pub struct RequestThread {
    answer: oneshot::Receiver<TuiMessage>,
    _stop: oneshot::Sender<()>,
}

impl RequestThread {
    /// Run `request`; `wake` gets an event once its answer is there.
    pub fn start(
        request: impl Future<Output = TuiMessage> + Send + 'static,
        wake: mpsc::Sender<Event>,
    ) -> Self {
        let runtime = tokio::runtime::Handle::current();
        let (stop, stopped) = oneshot::channel::<()>();
        let (sender, answer) = oneshot::channel();
        std::thread::spawn(move || {
            runtime.block_on(async {
                tokio::select! {
                    biased;
                    _ = stopped => {}
                    message = request => {
                        // The screen may be gone: then nobody is waiting.
                        let _ = sender.send(message);
                        let _ = wake.send(Event::Answered);
                    }
                }
            });
        });
        Self {
            answer,
            _stop: stop,
        }
    }

    /// The answer, once.
    pub fn answer(&mut self) -> Option<TuiMessage> {
        self.answer.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_wakes_the_loop() {
        let (wake, woken) = mpsc::channel();
        let mut request = RequestThread::start(async { TuiMessage::Resize }, wake);
        assert!(matches!(
            woken.recv_timeout(Duration::from_secs(10)),
            Ok(Event::Answered)
        ));
        assert!(matches!(request.answer(), Some(TuiMessage::Resize)));
        assert!(request.answer().is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_request_goes_no_further() {
        let (wake, woken) = mpsc::channel();
        let (open, gate) = oneshot::channel::<()>();
        let reached = Arc::new(AtomicBool::new(false));
        let mark = Arc::clone(&reached);
        let request = RequestThread::start(
            async move {
                let _ = gate.await;
                mark.store(true, Ordering::SeqCst);
                TuiMessage::Resize
            },
            wake,
        );
        drop(request);
        // The thread has ended once it let go of its sender.
        assert!(matches!(
            woken.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        assert!(open.send(()).is_err(), "the request was dropped");
        assert!(!reached.load(Ordering::SeqCst));
    }
}
