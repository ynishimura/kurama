//! Event handling for the TUI

use crate::adapters::config::constants;
use crate::adapters::error::CoreError;
use crate::shell::tui::ground_query::EarlyInput;
use crossterm::event::{
    self, Event as CrosstermEvent, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::Position;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

/// Leaving a screen takes at most this long.
const LONGEST_POLL: Duration = Duration::from_millis(20);

/// TUI event types
#[derive(Debug, Clone)]
pub enum Event {
    /// Key press event; the mouse wheel is the arrow key of its direction
    Key(KeyEvent),
    /// The left mouse button went down there: `Terminal::target_at` says on
    /// what
    Pressed(Position),
    /// The frame has to be drawn again: the terminal was resized, or its
    /// background color became known
    Resize,
    /// Tick event for periodic updates
    Tick,
    /// Work done off the event loop has its answer
    Answered,
}

/// Event handler for the TUI
pub struct EventHandler {
    rx: mpsc::Receiver<Event>,
    _tx: mpsc::Sender<Event>,
    /// While set, the reader thread leaves stdin alone (another program
    /// has the terminal).
    paused: Arc<AtomicBool>,
    /// Set by the reader thread while it honours `paused`.
    idle: Arc<AtomicBool>,
    /// Ends the reader thread once it is paused.
    closed: Arc<AtomicBool>,
    handler: thread::JoinHandle<()>,
}

/// The thread is out of `poll` before the handler is gone: the next screen,
/// or the shell, gets every key typed from then on.
impl Drop for EventHandler {
    fn drop(&mut self) {
        self.pause();
        self.closed.store(true, Ordering::SeqCst);
    }
}

impl EventHandler {
    /// Create a new event handler, which starts with what was typed before
    /// it could read, and reads what the terminal still owes first.
    pub fn new(early: EarlyInput) -> Self {
        let tick_rate = Duration::from_millis(constants::tui::TICK_RATE_MS);
        let (tx, rx) = mpsc::channel();
        let EarlyInput {
            events,
            mut pending,
        } = early;
        for event in events {
            // The receiver is right here.
            let _ = tx.send(event);
        }

        let event_tx = tx.clone();
        let paused = Arc::new(AtomicBool::new(false));
        let idle = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));
        let pause_flag = Arc::clone(&paused);
        let idle_flag = Arc::clone(&idle);
        let closed_flag = Arc::clone(&closed);
        let handler = thread::spawn(move || {
            let mut last_tick = std::time::Instant::now();

            loop {
                if pause_flag.load(Ordering::SeqCst) {
                    if let Some(pending) = pending.take() {
                        pending.finish();
                    }
                    if closed_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    idle_flag.store(true, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(20));
                    continue;
                }
                idle_flag.store(false, Ordering::SeqCst);
                let timeout = tick_rate
                    .checked_sub(last_tick.elapsed())
                    .unwrap_or_else(|| Duration::from_secs(0));

                // In short waits: `pause` waits for the current one to end.
                let limit = timeout.min(LONGEST_POLL);
                let events = match &mut pending {
                    Some(answer) => answer.read(io::stdin(), limit),
                    None => read_event(limit).into_iter().collect(),
                };
                pending.take_if(|answer| answer.is_over());
                if events
                    .into_iter()
                    .any(|event| event_tx.send(event).is_err())
                {
                    break;
                }

                if last_tick.elapsed() >= tick_rate {
                    if event_tx.send(Event::Tick).is_err() {
                        break;
                    }
                    last_tick = std::time::Instant::now();
                }
            }
        });

        Self {
            rx,
            _tx: tx,
            paused,
            idle,
            closed,
            handler,
        }
    }

    /// Stop reading stdin until `resume`. Returns once the reader thread is
    /// out of `poll`, which reads and queues a key on its own: a key typed
    /// afterwards belongs to the other program. What the terminal owes does
    /// not: it is waited for, within a bound.
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        while !self.idle.load(Ordering::SeqCst) && !self.handler.is_finished() {
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// `idle` is cleared here, not only when the thread wakes up, so a
    /// `pause` that follows at once cannot return on the previous one's flag.
    pub fn resume(&self) {
        self.idle.store(false, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
    }

    /// Drop the events queued so far: keys typed while an effect ran
    /// belong to the screen that was showing, not to the one that follows.
    pub fn drain(&self) {
        while self.rx.try_recv().is_ok() {}
    }

    /// A sender for work done off the event loop: `Answered` sent through it
    /// wakes the loop at once instead of at the next tick.
    pub fn waker(&self) -> mpsc::Sender<Event> {
        self._tx.clone()
    }

    /// Get the next event
    pub async fn next(&mut self) -> Result<Option<Event>, CoreError> {
        match self.rx.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err(CoreError::Internal(
                "Event handler disconnected".to_string(),
            )),
        }
    }
}

/// What arrives within `limit`, of what the screens act on.
fn read_event(limit: Duration) -> Option<Event> {
    if !event::poll(limit).unwrap_or(false) {
        return None;
    }
    match event::read().ok()? {
        CrosstermEvent::Key(key) => Some(Event::Key(key)),
        CrosstermEvent::Mouse(mouse) => mouse_event(mouse),
        CrosstermEvent::Resize(_, _) => Some(Event::Resize),
        _ => None,
    }
}

fn mouse_event(mouse: MouseEvent) -> Option<Event> {
    let arrow = |code| Some(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    match mouse.kind {
        MouseEventKind::ScrollUp => arrow(KeyCode::Up),
        MouseEventKind::ScrollDown => arrow(KeyCode::Down),
        MouseEventKind::Down(MouseButton::Left) => {
            Some(Event::Pressed(Position::new(mouse.column, mouse.row)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread still in `poll` would take the first key of the next screen.
    #[test]
    fn nothing_reads_the_keyboard_once_the_handler_is_dropped() {
        let events = EventHandler::new(EarlyInput::default());
        let idle = Arc::clone(&events.idle);
        assert!(!idle.load(Ordering::SeqCst));
        drop(events);
        assert!(idle.load(Ordering::SeqCst));
    }
}
