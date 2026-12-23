//! Event handling for the TUI

use crate::adapters::config::constants;
use crate::adapters::error::CoreError;
use crossterm::event::{
    self, Event as CrosstermEvent, KeyCode, KeyEvent, KeyModifiers, MouseEvent,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

/// `stop_reading` takes at most this long.
const LONGEST_POLL: Duration = Duration::from_millis(20);

/// How long a waiting screen leaves a key unread.
const EVENTS_WAIT: Duration = Duration::from_millis(50);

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
    /// A mouse button or the wheel: `Terminal::target_of` says what it is on
    Mouse(MouseEvent),
    /// Terminal resize event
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
            _tx: tx,
            closed,
        }
    }

    /// What `work` answers, or nothing once `q` or Ctrl-C was pressed. The
    /// other keys belong to the screen that shows that it waits, not to the
    /// one that follows.
    pub async fn unless_quit<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        let mut work = std::pin::pin!(work);
        loop {
            while let Ok(event) = self.rx.try_recv() {
                if matches!(event, Event::Key(key) if is_quit_key(&key)) {
                    return None;
                }
            }
            if let Ok(answer) = tokio::time::timeout(EVENTS_WAIT, &mut work).await {
                while self.rx.try_recv().is_ok() {}
                return Some(answer);
            }
        }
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

/// Whether the key ends a screen on which nothing is typed.
pub fn is_quit_key(key: &KeyEvent) -> bool {
    matches!(
        (key.code, key.modifiers),
        (KeyCode::Char('c'), KeyModifiers::CONTROL) | (KeyCode::Char('q'), KeyModifiers::NONE)
    )
}

/// What arrives within `limit`, of what the screens act on.
fn read_event(limit: Duration) -> Option<Event> {
    if !event::poll(limit).unwrap_or(false) {
        return None;
    }
    match event::read().ok()? {
        CrosstermEvent::Key(key) => Some(Event::Key(key)),
        CrosstermEvent::Mouse(mouse) => Some(Event::Mouse(mouse)),
        CrosstermEvent::Resize(_, _) => Some(Event::Resize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
