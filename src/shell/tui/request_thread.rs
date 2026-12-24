//! Runs one request beside the event loop, on a thread of its own: reading
//! the keys from 1Password blocks its thread until a person approves, and
//! the screen has to keep drawing, stopping and quitting meanwhile.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, PanicHookInfo, catch_unwind};
use std::sync::mpsc;

use tokio::sync::oneshot;

use crate::adapters::closing::finish_before_exit;
use crate::domain::types::Timestamp;
use crate::shell::tui::event::Event;
use crate::shell::tui::terminal::injected_failure;

/// As much as the main thread has: a description can nest deep.
const STACK_BYTES: usize = 8 * 1024 * 1024;

thread_local! {
    /// What a panic of the request this thread runs said.
    static PANIC: Cell<Option<String>> = const { Cell::new(None) };
    static RUNS_A_REQUEST: Cell<bool> = const { Cell::new(false) };
}

/// Keep what a panic says, if it is one of a request: the loop that waits for
/// it says so, and nobody does for a request that was stopped.
pub fn keep_panic(panic: &PanicHookInfo) -> bool {
    let kept = RUNS_A_REQUEST.get();
    if kept {
        let trace = Backtrace::capture();
        PANIC.set(Some(match trace.status() {
            BacktraceStatus::Captured => format!("{panic}\n{trace}"),
            _ => panic.to_string(),
        }));
    }
    kept
}

/// A request that is running. Dropping it stops the request at its next
/// await, and an answer that comes anyway has nowhere to go.
pub struct RequestThread<M> {
    /// The answer, or the panic that came instead.
    answer: oneshot::Receiver<Result<M, String>>,
    _stop: oneshot::Sender<()>,
}

impl<M: Send + 'static> RequestThread<M> {
    /// Run `request`; `wake` gets an event once its answer is there.
    pub fn start(
        request: impl Future<Output = M> + Send + 'static,
        wake: mpsc::Sender<Event>,
    ) -> Self {
        let runtime = tokio::runtime::Handle::current();
        let (stop, stopped) = oneshot::channel::<()>();
        let (sender, answer) = oneshot::channel();
        let (running, ended) = oneshot::channel::<()>();
        // Its `op` is ended by the thread, which an exit would not wait for.
        finish_before_exit(async {
            let _ = ended.await;
        });
        let run = move || {
            let _running = running;
            RUNS_A_REQUEST.set(true);
            let ended = catch_unwind(AssertUnwindSafe(|| {
                injected_failure("request").expect("a request can run");
                runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = stopped => None,
                        message = request => Some(message),
                    }
                })
            }));
            let answer = match ended {
                Ok(None) => return,
                Ok(Some(message)) => Ok(message),
                Err(_) => Err(PANIC.take().unwrap_or_default()),
            };
            // The screen may be gone: then nobody is waiting.
            let _ = sender.send(answer);
            let _ = wake.send(Event::Answered);
        };
        std::thread::Builder::new()
            .stack_size(STACK_BYTES)
            .spawn(run)
            .expect("a thread starts");
        Self {
            answer,
            _stop: stop,
        }
    }

    /// The answer, once. A panic of the request goes on here, on the thread
    /// whose end is the end of the screen.
    pub fn answer(&mut self) -> Option<M> {
        let answer = self.answer.try_recv().ok()?;
        Some(answer.unwrap_or_else(|panic| panic!("a request ended early: {panic}")))
    }
}

/// How long a request has run, once that is a second or more.
pub fn waited(started: Timestamp, now: Timestamp) -> String {
    match (now - started).num_seconds() {
        seconds @ 1.. => format!(" {seconds} s"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::closing::wait_for_closings;
    use crate::domain::types::TimeDelta;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    /// Not the difference of two clock readings cut to seconds: that says
    /// `1 s` a moment after a request that started just before the second.
    #[test]
    fn a_request_has_waited_a_second_once_a_whole_one_has_passed() {
        let started = Timestamp::from_timestamp(100, 900_000_000).unwrap();
        let after =
            |millis: i64| waited(started, started + TimeDelta::microseconds(millis * 1_000));
        assert_eq!(after(999), "");
        assert_eq!(after(1_000), " 1 s");
        assert_eq!(after(61_500), " 61 s");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_wakes_the_loop() {
        let (wake, woken) = mpsc::channel();
        let mut request = RequestThread::start(async { "answer" }, wake);
        assert!(matches!(
            woken.recv_timeout(Duration::from_secs(10)),
            Ok(Event::Answered)
        ));
        assert_eq!(request.answer(), Some("answer"));
        assert!(request.answer().is_none());
    }

    /// The loop would go on waiting for an answer that never comes.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_panic_of_the_request_reaches_the_loop() {
        let (wake, woken) = mpsc::channel();
        let mut request = RequestThread::<()>::start(async { panic!("boom") }, wake);
        assert!(woken.recv_timeout(Duration::from_secs(10)).is_ok());
        assert!(catch_unwind(AssertUnwindSafe(|| request.answer())).is_err());
    }

    /// What the request holds, its `op`, is gone before the process is.
    #[tokio::test(flavor = "multi_thread")]
    #[serial_test::serial]
    async fn the_exit_waits_for_the_end_of_a_dropped_request() {
        struct Held(Arc<AtomicBool>);
        impl Drop for Held {
            fn drop(&mut self) {
                std::thread::sleep(Duration::from_millis(300));
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let ended = Arc::new(AtomicBool::new(false));
        let held = Held(Arc::clone(&ended));
        let request = RequestThread::start(
            async move {
                let _held = held;
                std::future::pending::<()>().await
            },
            mpsc::channel().0,
        );
        drop(request);
        wait_for_closings(Duration::from_secs(20)).await;
        assert!(ended.load(Ordering::SeqCst));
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
