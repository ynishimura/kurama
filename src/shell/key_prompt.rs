//! Asks the person at the terminal for a key, for every command that keeps one.
//!
//! The question goes to stderr, so stdout keeps only data. The echo is off from
//! the first question until its answer was tried (`HiddenInput`): a person who
//! sees nothing happen pastes again. So is the line mode, which on macOS cuts a
//! line at 1024 bytes; the editing keys it gives are done here. The terminal
//! marks a paste, so one of several lines is one answer and its second line no
//! next one.
//!
//! The terminal is put back when the future is dropped, which is also how a
//! signal ends a run and how Ctrl-C leads back to the home screen (`way_out`),
//! and what was typed that no question took goes with it: it would be typed into
//! the shell. Ctrl-Z does nothing here, as it would leave a shell that shows
//! nothing of what is typed.

use std::io::{self, Stdin};
use std::ops::ControlFlow;
use std::os::fd::AsFd;

use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use rustix::termios::{
    LocalModes, OptionalActions, QueueSelector, SpecialCodeIndex, tcflush, tcgetattr, tcsetattr,
};
use zeroize::Zeroizing;

use crate::console::ask;
use crate::domain::functions::pasted_key::{Pasted, parse_pasted};
use crate::ports::PastedKeyError;
use crate::shell::tui::terminal::{can_ask_a_person, rewrites_stderr_lines};
use crate::shell::typed_input::read_typed;

const END_OF_INPUT: u8 = 0x04;
const BACKSPACE: [u8; 2] = [0x08, 0x7f];
const CLEAR_LINE: u8 = 0x15;

/// A grant tries it, which can take a while.
pub const TRYING_THE_CLIENT_SECRET: &str = "Trying the client secret ...\n";

/// Around a paste, from a terminal that marks one.
const PASTE_STARTS: &[u8] = b"\x1b[200~";
const PASTE_ENDS: &[u8] = b"\x1b[201~";

/// The one question for a key: `noun` is what the provider calls it, `name`
/// the source it is for and `command` what a person runs to be asked again.
pub struct KeyQuestion<'a> {
    pub noun: &'a str,
    pub name: &'a str,
    pub command: &'a str,
    /// Enter alone leaves the key that is there.
    pub can_keep: bool,
}

impl KeyQuestion<'_> {
    /// Show nothing of what is typed from here on, for a person who is asked.
    pub fn hide_input(&self) -> Result<HiddenInput, PastedKeyError> {
        let hidden = can_ask_a_person().then(HiddenInput::start);
        // Without a terminal the person is gone.
        hidden
            .and_then(Result::ok)
            .ok_or_else(|| PastedKeyError::NobodyToAsk {
                noun: self.noun.to_owned(),
                name: self.name.to_owned(),
                command: self.command.to_owned(),
            })
    }

    /// `None` for the key that is there.
    pub async fn ask(&self, hidden: &HiddenInput) -> Result<Option<Pasted>, PastedKeyError> {
        let Self { noun, name, .. } = self;
        let or_not = match self.can_keep {
            true => ", or Enter alone to keep the current one",
            false => "",
        };
        loop {
            hidden.drop_typed();
            ask(&format!(
                "Paste the {noun} for '{name}' (not shown) and press Enter{or_not}: "
            ));
            let typed = read_typed(read_line).await;
            // The Enter was not shown either.
            ask("\n");
            let nothing_pasted = PastedKeyError::NothingPasted {
                command: self.command.to_owned(),
            };
            let Some(typed) = typed else {
                return Err(nothing_pasted);
            };
            let pasted = match std::str::from_utf8(&typed) {
                Ok(text) => parse_pasted(text),
                Err(_) => Err("it is not text".to_owned()),
            };
            match pasted {
                Ok(Some(pasted)) => return Ok(Some(pasted)),
                Ok(None) if self.can_keep => return Ok(None),
                Ok(None) => return Err(nothing_pasted),
                Err(why) => ask(&format!("That is no {noun}: {why}.\n")),
            }
        }
    }
}

/// The line `keys` type, once Enter ends it; Ctrl-D ends it with none. From a
/// terminal that marks no paste, Enter does so once all that came with it is
/// taken: such a paste may start with a line end, and what follows one is a
/// mistake to name and no key to take the start of.
fn read_line(mut keys: &[u8]) -> ControlFlow<Option<Zeroizing<Vec<u8>>>> {
    let mut line = Zeroizing::new(Vec::with_capacity(keys.len()));
    let mut ended = false;
    while let Some((&key, rest)) = keys.split_first() {
        if let Some(pasted) = keys.strip_prefix(PASTE_STARTS) {
            let mut places = pasted.windows(PASTE_ENDS.len());
            let Some(length) = places.position(|place| place == PASTE_ENDS) else {
                return ControlFlow::Continue(());
            };
            line.extend_from_slice(&pasted[..length]);
            keys = &pasted[length + PASTE_ENDS.len()..];
            continue;
        }
        match key {
            END_OF_INPUT => return ControlFlow::Break(None),
            CLEAR_LINE => line.clear(),
            _ if BACKSPACE.contains(&key) => {
                // The bytes of a character after its first one.
                while line.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {}
            }
            _ => {
                ended |= matches!(key, b'\n' | b'\r');
                line.push(key);
            }
        }
        keys = rest;
    }
    match ended {
        true => ControlFlow::Break(Some(line)),
        false => ControlFlow::Continue(()),
    }
}

/// The terminal shows nothing of what is typed until this is dropped.
pub struct HiddenInput {
    stdin: Stdin,
}

impl HiddenInput {
    fn start() -> io::Result<Self> {
        let stdin = io::stdin();
        let mut hidden = tcgetattr(stdin.as_fd())?;
        // For how it was, which every way out puts back like this.
        enable_raw_mode()?;
        let started = Self { stdin };
        hidden
            .local_modes
            .remove(LocalModes::ECHO | LocalModes::ECHONL | LocalModes::ICANON);
        // Ctrl-V, Ctrl-O and the like are input as well.
        hidden.local_modes.remove(LocalModes::IEXTEN);
        hidden.special_codes[SpecialCodeIndex::VMIN] = 1;
        hidden.special_codes[SpecialCodeIndex::VTIME] = 0;
        for stops in [SpecialCodeIndex::VSUSP, SpecialCodeIndex::VQUIT] {
            hidden.special_codes[stops] = libc::_POSIX_VDISABLE;
        }
        // Ctrl-C is a signal here, and a line end needs no carriage return.
        tcsetattr(started.stdin.as_fd(), OptionalActions::Now, &hidden)?;
        // A dumb terminal would show it.
        if rewrites_stderr_lines() {
            execute!(io::stderr(), EnableBracketedPaste)?;
        }
        Ok(started)
    }

    /// What was typed before a question is no answer to it.
    fn drop_typed(&self) {
        let _ = tcflush(self.stdin.as_fd(), QueueSelector::IFlush);
    }
}

impl Drop for HiddenInput {
    fn drop(&mut self) {
        self.drop_typed();
        let _ = disable_raw_mode();
        if rewrites_stderr_lines() {
            let _ = execute!(io::stderr(), DisableBracketedPaste);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rstest::rstest]
    #[case("key\n", "key\n")]
    #[case("key\r", "key\r")]
    #[case("\nkey\n", "\nkey\n")]
    #[case("one\ntwo\n", "one\ntwo\n")]
    #[case("kex\u{7f}y\u{8}y\n", "key\n")]
    #[case("ke\u{65e5}\u{7f}y\n", "key\n")]
    #[case("\u{7f}key\n", "key\n")]
    #[case("wrong\u{15}key\n", "key\n")]
    #[case("\u{1b}[200~key\u{1b}[201~\r", "key\r")]
    #[case("\u{1b}[200~one\rtwo\r\u{1b}[201~\r", "one\rtwo\r\r")]
    #[case("wrong\u{15}\u{1b}[200~key\u{1b}[201~\r", "key\r")]
    fn enter_ends_an_edited_line(#[case] keys: &str, #[case] line: &str) {
        let read = read_line(keys.as_bytes());
        assert_eq!(
            read,
            ControlFlow::Break(Some(line.as_bytes().to_vec().into()))
        );
    }

    #[rstest::rstest]
    #[case("key")]
    #[case("\u{1b}[200~one\r")]
    #[case("\u{1b}[200~one\rtwo\u{1b}[20")]
    #[case("\u{1b}[200~one\rtwo\r\u{1b}[201~")]
    fn a_line_goes_on_without_enter(#[case] keys: &str) {
        assert_eq!(read_line(keys.as_bytes()), ControlFlow::Continue(()));
    }

    #[rstest::rstest]
    #[case("\u{4}")]
    #[case("key\u{4}")]
    #[case("key\u{4}more\n")]
    fn ctrl_d_ends_a_line_without_an_answer(#[case] keys: &str) {
        assert_eq!(read_line(keys.as_bytes()), ControlFlow::Break(None));
    }
}
