//! Event handling for the TUI

use crate::adapters::config::constants;
use crate::adapters::error::CoreError;
use crate::domain::types::Secret;
use crossterm::event::{
    self, Event as CrosstermEvent, KeyCode, KeyEvent, MouseEvent, MouseEventKind,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

/// `stop_reading` takes at most this long.
const LONGEST_POLL: Duration = Duration::from_millis(20);

/// Held while the reader thread, of which a process has one at a time, is in
/// `poll`: crossterm reads and queues a key there on its own.
static READING: Mutex<()> = Mutex::new(());
/// The reader thread leaves stdin alone.
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Keep the reader thread off stdin until `start_reading`: a key typed once
/// this has returned belongs to whoever reads next.
pub fn stop_reading() {
    STOPPED.store(true, Ordering::SeqCst);
    drop(READING.lock());
}

/// Let the reader thread read stdin again.
pub fn start_reading() {
    STOPPED.store(false, Ordering::SeqCst);
}

/// TUI event types
#[derive(Debug, Clone)]
pub enum Event {
    /// Key press event
    Key(KeyEvent),
    /// Text pasted at once, which `run_application` types into the input that
    /// is open, if there is one
    Paste(Secret),
    /// A mouse button or the wheel: `Terminal::target_of` says what it is on
    Mouse(MouseEvent),
    /// Terminal resize event
    Resize,
    /// Tick event for periodic updates
    Tick,
    /// Work done off the event loop has its answer
    Answered,
}

impl Event {
    /// Whether it is a click, which is looked up in the frame on screen.
    pub fn is_click(&self) -> bool {
        matches!(self, Self::Mouse(mouse) if matches!(mouse.kind, MouseEventKind::Down(_)))
    }
}

/// Event handler for the TUI
pub struct EventHandler {
    rx: mpsc::Receiver<Event>,
    /// What `peek` has taken from `rx`.
    ahead: Option<Event>,
    _tx: mpsc::Sender<Event>,
    /// Ends the reader thread.
    closed: Arc<AtomicBool>,
}

/// The thread is out of `poll` before the handler is gone: the next screen,
/// or the shell, gets every key typed from then on.
impl Drop for EventHandler {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        stop_reading();
    }
}

impl Default for EventHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl EventHandler {
    /// Create a new event handler
    pub fn new() -> Self {
        let tick_rate = Duration::from_millis(constants::tui::TICK_RATE_MS);
        let (tx, rx) = mpsc::channel();

        let event_tx = tx.clone();
        let closed = Arc::new(AtomicBool::new(false));
        let closed_flag = Arc::clone(&closed);
        start_reading();
        thread::spawn(move || {
            let mut last_tick = std::time::Instant::now();

            loop {
                let timeout = tick_rate
                    .checked_sub(last_tick.elapsed())
                    .unwrap_or_else(|| Duration::from_secs(0));

                // In short waits: `stop_reading` waits for the current one.
                let reading = READING.lock();
                if closed_flag.load(Ordering::SeqCst) {
                    break;
                }
                if STOPPED.load(Ordering::SeqCst) {
                    drop(reading);
                    thread::sleep(LONGEST_POLL);
                    continue;
                }
                let event = read_event(timeout.min(LONGEST_POLL));
                drop(reading);
                if event.is_some_and(|event| event_tx.send(event).is_err()) {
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
            ahead: None,
            _tx: tx,
            closed,
        }
    }

    /// A sender for work done off the event loop: `Answered` sent through it
    /// wakes the loop at once instead of at the next tick.
    pub fn waker(&self) -> mpsc::Sender<Event> {
        self._tx.clone()
    }

    /// The event `next` will return, if it is here already.
    pub fn peek(&mut self) -> Option<&Event> {
        if self.ahead.is_none() {
            self.ahead = self.rx.try_recv().ok();
        }
        self.ahead.as_ref()
    }

    /// Get the next event
    pub async fn next(&mut self) -> Result<Option<Event>, CoreError> {
        if let Some(event) = self.ahead.take() {
            return Ok(Some(event));
        }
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
        CrosstermEvent::Paste(text) => Some(Event::Paste(Secret::new(text))),
        CrosstermEvent::Mouse(mouse) => Some(Event::Mouse(mouse)),
        CrosstermEvent::Resize(_, _) => Some(Event::Resize),
        CrosstermEvent::FocusGained | CrosstermEvent::FocusLost => None,
    }
}

/// A paste as the characters it is made of, less the space around it. A line
/// end in it is one of them and no Enter, which would answer the question it
/// is pasted into; what the text is for says whether it may hold one.
pub fn type_paste(text: &Secret) -> impl Iterator<Item = KeyEvent> {
    let characters = text.expose().trim().chars();
    characters.map(|character| match character {
        '\r' => KeyCode::Char('\n').into(),
        other => KeyCode::Char(other).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Terminals send a carriage return for a line end.
    #[test]
    fn a_paste_is_typed_and_presses_no_enter() {
        let pasted = Secret::new(" one\rtwo\u{1b}\t3\r\n");
        let typed: Vec<KeyEvent> = type_paste(&pasted).collect();
        let keys = "one\ntwo\u{1b}\t3".chars().map(KeyCode::Char);
        assert_eq!(typed, keys.map(KeyEvent::from).collect::<Vec<_>>());
    }

    /// The loop looks ahead; no event is lost or passes another by that.
    #[tokio::test]
    async fn a_look_ahead_leaves_the_events_in_their_order() {
        let (tx, rx) = mpsc::channel();
        let mut events = EventHandler {
            rx,
            ahead: None,
            _tx: tx.clone(),
            closed: Arc::default(),
        };
        assert!(events.peek().is_none());
        for event in [Event::Resize, Event::Answered] {
            tx.send(event).unwrap();
        }
        assert!(matches!(events.peek(), Some(Event::Resize)));
        assert!(matches!(events.peek(), Some(Event::Resize)));
        assert!(matches!(events.next().await, Ok(Some(Event::Resize))));
        assert!(matches!(events.next().await, Ok(Some(Event::Answered))));
        assert!(matches!(events.next().await, Ok(None)));
    }

    /// A thread still in `poll` would take the first key of the next screen.
    #[test]
    fn nothing_reads_the_keyboard_once_the_handler_is_dropped() {
        let events = EventHandler::new();
        assert!(!STOPPED.load(Ordering::SeqCst));
        let poll = READING.lock().unwrap();
        let leaving = thread::spawn(move || drop(events));
        thread::sleep(LONGEST_POLL);
        assert!(!leaving.is_finished());
        drop(poll);
        leaving.join().unwrap();
        assert!(STOPPED.load(Ordering::SeqCst));
    }
}
