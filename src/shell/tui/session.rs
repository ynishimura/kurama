//! Shared terminal session and event loop for TUI screens.

use std::time::Duration;

use crossterm::event::{MouseEvent, MouseEventKind};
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
    /// Whether a paste is typed into the input that is open. Any other one comes
    /// as [`Event::Paste`]: on a list its characters would be keys, and one of
    /// them quits.
    fn types_pastes(&self) -> bool;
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
/// Frames are left out while a further event waits (`Terminal::draw` says for
/// how long), so that keys that are held end with the last one however long a
/// frame takes. The mouse is looked up in the frame on screen, so what came
/// before it is drawn first; a wheel that turns on stays on the pane it is on.
pub async fn run_application<A: TuiApplication + ?Sized>(
    app: &mut A,
    terminal: &mut Terminal,
    events: &mut EventHandler,
) -> Result<(), CoreError> {
    app.draw(terminal)?;
    app.initialize(terminal, events).await?;
    app.draw(terminal)?;

    let mut wheel_turns = false;
    while !app.should_exit() {
        let event = match events.next().await? {
            Some(event) => event,
            None => {
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            }
        };
        let is_looked_up = match &event {
            Event::Mouse(mouse) => !(wheel_turns && is_wheel(mouse)),
            _ => false,
        };
        wheel_turns = matches!(&event, Event::Mouse(mouse) if is_wheel(mouse));
        let is_paste = matches!(event, Event::Paste(_));
        // An answer that is taken with the event may draw before the look-up.
        terminal.skips_frames = !is_looked_up && (is_paste || events.peek().is_some());
        if is_looked_up && terminal.owes_a_frame {
            app.draw(terminal)?;
        }
        match event {
            Event::Paste(text) if app.types_pastes() => {
                for key in type_paste(&text) {
                    app.handle_event(Event::Key(key), terminal, events).await?;
                }
            }
            event => app.handle_event(event, terminal, events).await?,
        }
        terminal.skips_frames = events.peek().is_some();
        if terminal.owes_a_frame {
            app.draw(terminal)?;
        }
    }

    Ok(())
}

fn is_wheel(mouse: &MouseEvent) -> bool {
    matches!(
        mouse.kind,
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
    )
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton};
    use ratatui::layout::Rect;

    use super::*;
    use crate::shell::tui::clicks::{ClickMap, ClickTarget, Pane};

    /// A list the mouse finds until a box is over it, which a key opens, or an
    /// answer that is taken with the next event.
    #[derive(Default)]
    struct Screen {
        answer: bool,
        is_boxed: bool,
        handling: Duration,
        drawing: Duration,
        frames: AtomicUsize,
        types_pastes: bool,
        /// Events until it ends.
        left: usize,
        found: Vec<Option<ClickTarget>>,
        /// What came as a paste, and what as keys.
        pasted: Vec<String>,
        typed: String,
    }

    #[async_trait::async_trait]
    impl TuiApplication for Screen {
        fn should_exit(&self) -> bool {
            self.left == 0
        }

        fn types_pastes(&self) -> bool {
            self.types_pastes
        }

        fn draw(&self, terminal: &mut Terminal) -> Result<(), CoreError> {
            terminal.draw(|_| {
                self.frames.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(self.drawing);
                let mut clicks = ClickMap::default();
                if !self.is_boxed {
                    let area = Rect::new(0, 0, 1, 1);
                    clicks.add(area, ClickTarget::Row { row: 0, first: 0 });
                    clicks.add_pane(area, Pane::List);
                }
                clicks
            })
        }

        async fn initialize(
            &mut self,
            _terminal: &mut Terminal,
            _events: &mut EventHandler,
        ) -> Result<(), CoreError> {
            Ok(())
        }

        async fn handle_event(
            &mut self,
            event: Event,
            terminal: &mut Terminal,
            _events: &mut EventHandler,
        ) -> Result<(), CoreError> {
            self.left -= 1;
            if std::mem::take(&mut self.answer) {
                self.is_boxed = true;
                self.draw(terminal)?;
            }
            std::thread::sleep(self.handling);
            match event {
                Event::Key(KeyEvent {
                    code: KeyCode::Char(ch),
                    ..
                }) => self.typed.push(ch),
                Event::Paste(text) => self.pasted.push(text.expose().to_owned()),
                Event::Key(_) => self.is_boxed = true,
                Event::Mouse(mouse) => self.found.push(terminal.target_of(mouse)),
                _ => return Ok(()),
            }
            self.draw(terminal)
        }
    }

    /// Whole where the screen takes it so, else as the characters of its input.
    #[tokio::test]
    async fn a_paste_is_typed_or_comes_whole() {
        for types_pastes in [false, true] {
            let mut screen = Screen {
                types_pastes,
                left: if types_pastes { 3 } else { 1 },
                ..Screen::default()
            };
            let mut terminal = Terminal::without_a_screen();
            let paste = Event::Paste("a\rb".into());
            let mut events = EventHandler::with_waiting(vec![paste]);
            let running = run_application(&mut screen, &mut terminal, &mut events);
            // One that gets nothing of it never ends.
            tokio::time::timeout(Duration::from_secs(5), running)
                .await
                .expect("the paste arrives")
                .unwrap();
            let (pasted, typed) = (screen.pasted.concat(), screen.typed);
            match types_pastes {
                true => assert_eq!((pasted.as_str(), typed.as_str()), ("", "a\nb")),
                false => assert_eq!((pasted.as_str(), typed.as_str()), ("a\rb", "")),
            }
        }
    }

    const CLICK: MouseEventKind = MouseEventKind::Down(MouseButton::Left);
    const WHEEL: MouseEventKind = MouseEventKind::ScrollDown;

    fn key() -> Event {
        Event::Key(KeyCode::Down.into())
    }

    fn mouse(kind: MouseEventKind) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        })
    }

    /// Run `screen` on `events` that all wait from the start. The two frames
    /// it opens with are not counted.
    async fn run(mut screen: Screen, events: Vec<Event>) -> (usize, Vec<Option<ClickTarget>>) {
        screen.left = events.len();
        let mut terminal = Terminal::without_a_screen();
        let mut events = EventHandler::with_waiting(events);
        run_application(&mut screen, &mut terminal, &mut events)
            .await
            .unwrap();
        assert!(!terminal.owes_a_frame, "the last event is on screen");
        (screen.frames.into_inner() - 2, screen.found)
    }

    #[tokio::test]
    async fn keys_that_wait_are_drawn_once() {
        let slow_to_draw = Screen {
            drawing: Duration::from_millis(50),
            ..Screen::default()
        };
        let (frames, _) = run(slow_to_draw, vec![key(); 40]).await;
        assert!((1..=5).contains(&frames), "{frames} frames");
    }

    #[tokio::test]
    async fn keys_that_are_slow_to_apply_are_drawn_meanwhile() {
        let slow_to_apply = Screen {
            handling: Duration::from_millis(40),
            ..Screen::default()
        };
        let (frames, _) = run(slow_to_apply, vec![key(); 12]).await;
        assert!((4..=12).contains(&frames), "{frames} frames");
    }

    #[tokio::test]
    async fn the_mouse_finds_what_the_event_before_it_drew() {
        for kind in [CLICK, WHEEL] {
            let (_, found) = run(Screen::default(), vec![mouse(kind), key(), mouse(kind)]).await;
            assert!(found[0].is_some(), "{kind:?}");
            assert_eq!(found[1], None, "{kind:?} under the box");
        }
    }

    /// The database and S3 explorers, and jq in the API explorer.
    #[tokio::test]
    async fn the_mouse_finds_what_an_answer_taken_with_it_drew() {
        for kind in [CLICK, WHEEL] {
            let answered = Screen {
                answer: true,
                ..Screen::default()
            };
            let (_, found) = run(answered, vec![mouse(kind), key()]).await;
            assert_eq!(found, [None], "{kind:?} under the box");
        }
    }

    #[tokio::test]
    async fn a_wheel_that_turns_on_is_not_drawn_for_each_step() {
        let (frames, found) = run(Screen::default(), vec![mouse(WHEEL); 40]).await;
        assert!((1..=5).contains(&frames), "{frames} frames");
        assert!(found.iter().all(Option::is_some));
    }
}
