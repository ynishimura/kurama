//! Terminal management for the TUI, and the one decision whether a run is interactive

use crate::adapters::error::CoreError;
use crate::console::may_ask;
use crate::shell::agent_policy::is_agent_run;
use crate::shell::tui::clicks::{ClickMap, ClickTarget};
use crate::shell::tui::event::{start_reading, stop_reading};
use crate::shell::tui::request_thread::keep_panic;
use crate::shell::tui::terminal_query::{ask, ask_ground};
use crate::shell::tui::theme::Palette;
use crossterm::{
    cursor::Show,
    event::{DisableBracketedPaste, EnableBracketedPaste, MouseEvent},
    execute, queue,
    style::Print,
    terminal::{
        BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate, EnterAlternateScreen,
        LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, is_raw_mode_enabled,
    },
};
use ratatui::prelude::*;
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock};
use std::time::{Duration, Instant};

// Whether a run is interactive is decided here and nowhere else
// (`tests/architecture/`): a stream that is a terminal counts only when the
// run was not declared non-interactive. An agent's run (`KURAMA_AGENT`) is
// declared so, since an agent reads bytes and answers no screen, whatever
// its harness attached: it gets what a pipe gets.

/// Both TUI entry points require interactive streams and cursor addressing.
pub fn supports_tui() -> bool {
    person_at(io::stdin().is_terminal() && io::stdout().is_terminal()) && addresses_the_cursor()
}

/// Whether progress may rewrite a line on stderr in place, and a log line
/// carry ANSI styles.
///
/// A carriage return means nothing in a file and nothing on a dumb terminal,
/// where the intended single line becomes one fragment per update. This is the
/// same rule `supports_tui` applies to the screen, stated once.
pub fn rewrites_stderr_lines() -> bool {
    person_at(io::stderr().is_terminal()) && addresses_the_cursor()
}

/// Whether stdout is read by a person, who gets a JSON body laid out and
/// fewer logs; anyone else gets the bytes a pipe gets.
pub fn stdout_is_interactive() -> bool {
    person_at(io::stdout().is_terminal())
}

/// Whether a person could answer a login prompt, and so whether a JSON run
/// keeps stderr for one: stdin and stderr are terminals. Blind to the
/// declaration on purpose: it changes what a run shows, never how it
/// authenticates.
pub fn can_prompt_a_person() -> bool {
    io::stdin().is_terminal() && stderr_is_a_terminal()
}

/// Whether stderr is a terminal a login prompt would reach; see
/// `can_prompt_a_person`.
pub fn stderr_is_a_terminal() -> bool {
    io::stderr().is_terminal()
}

/// Whether a run may ask something and wait for the answer: a person could
/// answer, the run was not declared an agent's, and no kurama screen has
/// the terminal.
pub fn can_ask_a_person() -> bool {
    person_at(can_prompt_a_person()) && may_ask()
}

fn person_at(terminal: bool) -> bool {
    terminal && !is_agent_run()
}

fn addresses_the_cursor() -> bool {
    std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

/// NO_COLOR with a value, as https://no-color.org asks.
fn colors_are_off() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
}

/// Report the buttons and the wheel (1000), in the form without a column
/// limit (1006). `EnableMouseCapture` would also report every movement.
const CAPTURE_MOUSE: Print<&str> = Print("\x1b[?1000h\x1b[?1006h");
const RELEASE_MOUSE: &str = "\x1b[?1006l\x1b[?1000l";

/// A screen of this process has captured the mouse.
static MOUSE_CAPTURED: AtomicBool = AtomicBool::new(false);

/// Leave the terminal to the shell or another program as it was before the
/// screen: the alternate screen left, the cursor shown, pastes unmarked, the
/// mouse released and none of its reports on the way to stdin, raw mode off.
pub fn leave_screen(output: &mut impl Write) -> io::Result<()> {
    stop_reading();
    // Leaving in the middle of a frame would leave its update open.
    execute!(
        output,
        EndSynchronizedUpdate,
        DisableBracketedPaste,
        LeaveAlternateScreen,
        Show
    )?;
    if MOUSE_CAPTURED.load(Ordering::SeqCst) {
        // What the terminal reports until it has read this would be typed into
        // what comes next.
        ask(output, RELEASE_MOUSE)?;
    }
    disable_raw_mode()
}

/// From now on a panic that ends a screen is reported after leaving it: the
/// alternate screen would take the report along. One on another thread does not
/// end the screen.
fn report_panics_below_the_screen() {
    static REPORTED: Once = Once::new();
    REPORTED.call_once(|| {
        let report = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic| {
            if keep_panic(panic) {
                return;
            }
            let ends_the_screen = std::thread::current().name() == Some("main")
                && is_raw_mode_enabled().unwrap_or(false);
            if ends_the_screen {
                let _ = leave_screen(&mut io::stdout());
            }
            report(panic);
            if ends_the_screen {
                // Not eprintln: a panic in here aborts.
                let _ = writeln!(
                    io::stderr(),
                    "This is a bug in kurama. Report the lines above, less anything private, at {}/issues",
                    env!("CARGO_PKG_REPOSITORY")
                );
            }
        }));
    });
}

/// What the screens of this process are painted with. The terminal is asked
/// for its background by the first one, before anything reads stdin; keys
/// typed in the milliseconds until it has answered are dropped.
fn choose_palette(output: &mut impl Write) -> Palette {
    static PALETTE: OnceLock<Palette> = OnceLock::new();
    if colors_are_off() {
        return Palette::Monochrome;
    }
    *PALETTE.get_or_init(|| ask_ground(output).map_or(Palette::Dark, Palette::for_ground))
}

/// Keys that come faster than they are applied are still seen to do something.
const FRAME_IS_DUE: Duration = Duration::from_millis(100);

/// Terminal wrapper for the TUI
pub struct Terminal {
    terminal: ratatui::Terminal<CrosstermBackend<Box<dyn Write + Send>>>,
    palette: Palette,
    /// `[tui] mouse`: clicks and the wheel come here instead of selecting
    /// text.
    mouse: bool,
    /// What a click on the last frame selects.
    clicks: ClickMap,
    drawn_at: Instant,
    /// What comes next changes the frame at once: it is not worth its time
    /// while the one on screen is younger than `FRAME_IS_DUE`.
    pub skips_frames: bool,
    /// A frame was skipped, and none was drawn since.
    pub owes_a_frame: bool,
}

impl Terminal {
    /// Create a new terminal
    pub fn new(mouse: bool) -> Result<Self, CoreError> {
        report_panics_below_the_screen();
        enable_raw_mode().map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        // Until the terminal exists its `Drop` cannot run: this undoes the
        // steps taken so far when a later one fails.
        let mut partial = PartialSetup {
            alternate_screen: false,
        };
        let mut stdout = io::stdout();

        injected_failure("alternate_screen")?;
        execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)
            .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        partial.alternate_screen = true;
        let palette = choose_palette(&mut stdout);

        injected_failure("terminal")?;
        let backend = CrosstermBackend::new(Box::new(stdout) as Box<dyn Write + Send>);
        let terminal = ratatui::Terminal::new(backend)
            .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        std::mem::forget(partial);

        let mut terminal = Self {
            terminal,
            palette,
            mouse,
            clicks: ClickMap::default(),
            drawn_at: Instant::now(),
            skips_frames: false,
            owes_a_frame: false,
        };
        terminal.capture_mouse()?;
        injected_failure("mouse")?;
        Ok(terminal)
    }

    /// One whose frames go nowhere, for a test of what is drawn when.
    #[cfg(test)]
    pub fn without_a_screen() -> Self {
        let nowhere = CrosstermBackend::new(Box::new(io::sink()) as Box<dyn Write + Send>);
        let options = ratatui::TerminalOptions {
            viewport: ratatui::Viewport::Fixed(Rect::new(0, 0, 20, 5)),
        };
        Self {
            terminal: ratatui::Terminal::with_options(nowhere, options).unwrap(),
            palette: Palette::Monochrome,
            mouse: false,
            clicks: ClickMap::default(),
            drawn_at: Instant::now(),
            skips_frames: false,
            owes_a_frame: false,
        }
    }

    fn capture_mouse(&mut self) -> Result<(), CoreError> {
        if self.mouse {
            MOUSE_CAPTURED.store(true, Ordering::SeqCst);
            execute!(self.terminal.backend_mut(), CAPTURE_MOUSE)
                .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        }
        Ok(())
    }

    /// What the mouse asks of the frame on screen.
    pub fn target_of(&self, mouse: MouseEvent) -> Option<ClickTarget> {
        self.clicks.target_of(mouse)
    }

    /// Draw to the terminal, which shows the frame once it is whole: one
    /// that does not know synchronized updates ignores the two marks.
    pub fn draw<F>(&mut self, f: F) -> Result<(), CoreError>
    where
        F: FnOnce(&mut Frame) -> ClickMap,
    {
        self.owes_a_frame = self.skips_frames && self.drawn_at.elapsed() < FRAME_IS_DUE;
        if self.owes_a_frame {
            return Ok(());
        }
        let palette = self.palette;
        let drawn = queue!(self.terminal.backend_mut(), BeginSynchronizedUpdate).and_then(|()| {
            self.terminal.draw(|frame| {
                self.clicks = f(frame);
                palette.apply(frame.buffer_mut());
                injected_failure("draw").expect("a frame can be drawn");
            })?;
            Ok(())
        });
        let shown = execute!(self.terminal.backend_mut(), EndSynchronizedUpdate);
        self.drawn_at = Instant::now();
        drawn
            .and(shown)
            .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))
    }

    /// Give the terminal to another program (`$EDITOR`): leave the
    /// alternate screen and raw mode until `resume`.
    pub fn suspend(&mut self) -> Result<(), CoreError> {
        leave_screen(self.terminal.backend_mut())
            .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))
    }

    /// Take the terminal back after `suspend`; the next draw repaints it all.
    pub fn resume(&mut self) -> Result<(), CoreError> {
        enable_raw_mode().map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        execute!(
            self.terminal.backend_mut(),
            EnterAlternateScreen,
            EnableBracketedPaste,
            Clear(ClearType::All)
        )
        .map_err(|e| CoreError::Other(format!("Terminal I/O error: {}", e)))?;
        self.capture_mouse()?;
        // Both buffers blank: the next draw diffs against an empty screen
        // and repaints everything. (`Terminal::clear` would ask the terminal
        // for the cursor position and wait for an answer.)
        self.terminal.swap_buffers();
        self.terminal.swap_buffers();
        start_reading();
        Ok(())
    }

    /// Restore the terminal to its original state. Raw mode is the last to go, so
    /// without it the screen has been left already.
    pub fn restore(&mut self) -> Result<(), CoreError> {
        if !is_raw_mode_enabled().unwrap_or(true) {
            return Ok(());
        }
        self.suspend()
    }
}

/// Raw mode, and the alternate screen once entered, of a `Terminal::new`
/// that has not finished; dropped on its failure, forgotten on its success.
struct PartialSetup {
    alternate_screen: bool,
}

impl Drop for PartialSetup {
    fn drop(&mut self) {
        if self.alternate_screen {
            let _ = execute!(io::stdout(), DisableBracketedPaste, LeaveAlternateScreen);
        }
        let _ = disable_raw_mode();
    }
}

/// A scenario makes the step `KURAMA_TEST_TERMINAL_FAILS_AT` names fail,
/// since a real terminal cannot be made to: one of the initialization, or
/// `draw` or `request`, which panic.
#[cfg(feature = "test-fakes")]
pub fn injected_failure(step: &str) -> Result<(), CoreError> {
    if std::env::var("KURAMA_TEST_TERMINAL_FAILS_AT").is_ok_and(|failing| failing == step) {
        return Err(CoreError::Other(format!(
            "Terminal I/O error: injected failure at {step}"
        )));
    }
    Ok(())
}

#[cfg(not(feature = "test-fakes"))]
pub fn injected_failure(_step: &str) -> Result<(), CoreError> {
    Ok(())
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // Best effort to restore terminal
        let _ = self.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::utils::test_env;
    use crate::shell::agent_policy::AGENT_ENV;

    /// The tests may themselves run under an agent.
    #[test]
    #[serial_test::serial]
    fn an_agent_run_is_no_person_whatever_its_streams_are() {
        const MARKS: [&str; 3] = [AGENT_ENV, "CLAUDE_CODE_CHILD_SESSION", "CODEX_THREAD_ID"];
        let before = MARKS.map(std::env::var_os);
        for mark in MARKS {
            test_env::set_or_remove(mark, None::<&str>);
        }
        for (value, person) in [(None, true), (Some("0"), false), (Some("1"), false)] {
            test_env::set_or_remove(AGENT_ENV, value);
            assert_eq!(person_at(true), person, "KURAMA_AGENT={value:?}");
            assert!(
                !person_at(false),
                "a pipe is never a person, KURAMA_AGENT={value:?}"
            );
        }
        for (mark, value) in MARKS.iter().zip(before) {
            test_env::set_or_remove(mark, value);
        }
    }
}
