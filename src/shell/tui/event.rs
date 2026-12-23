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
                let limit = timeout.min(LONGEST_POLL);
                let reading = READING.lock();
                if closed_flag.load(Ordering::SeqCst) {
                    break;
                }
                if STOPPED.load(Ordering::SeqCst) {
                    drop(reading);
                    thread::sleep(LONGEST_POLL);
                    continue;
                }
                let events = match &mut pending {
                    Some(answer) => answer.read(io::stdin(), limit),
                    None => read_event(limit).into_iter().collect(),
                };
                drop(reading);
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
            closed,
        }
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
        assert!(!STOPPED.load(Ordering::SeqCst));
        drop(events);
        assert!(STOPPED.load(Ordering::SeqCst));
        assert!(READING.try_lock().is_ok());
    }
}
