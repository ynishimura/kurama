//! Shared terminal session and event loop for TUI screens.

use std::time::Duration;

use tokio::sync::oneshot;

use crate::adapters::config::tui::TuiConfig;
use crate::adapters::error::CoreError;
use crate::shell::tui::event::{Event, EventHandler, type_paste};
use crate::shell::tui::terminal::Terminal;

/// Resolves once the request it came with is to stop, or the screen is gone.
/// Each request has its own, so that no stop is taken for another's.
pub type StopSignal = oneshot::Receiver<()>;

/// A screen that participates in the shared TUI lifecycle.
#[async_trait::async_trait]
pub trait TuiApplication {
    fn should_exit(&self) -> bool;
    /// Whether an input is open: what is typed is its text and no key.
    fn takes_text(&self) -> bool;
    fn draw(&self, terminal: &mut Terminal) -> Result<(), CoreError>;
    async fn initialize(
        &mut self,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError>;
    async fn handle_event(
        &mut self,
        event: Event,
        terminal: &mut Terminal,
        events: &mut EventHandler,
    ) -> Result<(), CoreError>;
}

/// Run the common initial draw, event polling and redraw lifecycle.
///
/// A frame is left out while a further event waits, so that keys that are held
/// end with the last one however long a frame takes. A click finds the frame of
/// what it is applied to: none is left out before it or while it is handled.
pub async fn run_application<A: TuiApplication + ?Sized>(
    app: &mut A,
    terminal: &mut Terminal,
    events: &mut EventHandler,
) -> Result<(), CoreError> {
    app.draw(terminal)?;
    app.initialize(terminal, events).await?;
    app.draw(terminal)?;

    while !app.should_exit() {
        let event = match events.next().await? {
            Some(event) => event,
            None => {
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            }
        };
        match event {
            // On a list its characters would be keys, and one of them quits.
            Event::Paste(_) if !app.takes_text() => {}
            Event::Paste(text) => {
                terminal.skips_frames = true;
                for key in type_paste(&text) {
                    app.handle_event(Event::Key(key), terminal, events).await?;
                }
            }
            event => {
                terminal.skips_frames = !event.is_click() && is_outrun(events);
                app.handle_event(event, terminal, events).await?;
            }
        }
        terminal.skips_frames = is_outrun(events);
        if terminal.owes_a_frame {
            app.draw(terminal)?;
        }
    }

    Ok(())
}

/// Whether the next event is here already and needs no frame before it.
fn is_outrun(events: &mut EventHandler) -> bool {
    events.peek().is_some_and(|next| !next.is_click())
}

/// Own the alternate-screen terminal, event reader and held console output.
/// The session restores the terminal before releasing output when `run`
/// finishes, including when the screen returns an error.
pub struct TuiSession {
    terminal: Terminal,
    events: EventHandler,
    /// After `terminal`, so a dropped session shows it on the shell's screen.
    held_output: Option<crate::console::Hold>,
}

impl TuiSession {
    pub fn new(config: &TuiConfig) -> Result<Self, CoreError> {
        let held_output = crate::console::hold();
        let terminal = Terminal::new(config.mouse)?;
        Ok(Self {
            terminal,
            events: EventHandler::new(),
            held_output: Some(held_output),
        })
    }

    pub async fn run<A: TuiApplication + ?Sized>(&mut self, app: &mut A) -> Result<(), CoreError> {
        let run_result = run_application(app, &mut self.terminal, &mut self.events).await;
        let restore_result = self.terminal.restore();
        drop(self.held_output.take());
        run_result?;
        restore_result
    }
}
