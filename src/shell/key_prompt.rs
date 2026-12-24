//! Asks the person at the terminal for a key, for every command that keeps one.
//!
//! The question goes to stderr, so stdout keeps only data. The echo is off from
//! the first question until its answer was tried (`HiddenInput`): a person who
//! sees nothing happen pastes again. So is the line mode, which on macOS cuts a
//! line at 1024 bytes; the editing keys it gives are done here. The terminal is
//! put back when the future is dropped, which is also how a signal ends a run
//! (`way_out`), and what was typed that no question took goes with it: it would
//! be typed into the shell. Ctrl-Z does nothing here, as it would leave a shell
//! that shows nothing of what is typed.

use std::io::Stdin;
use std::os::fd::AsFd;

use rustix::termios::{
    LocalModes, OptionalActions, QueueSelector, SpecialCodeIndex, Termios, tcflush, tcgetattr,
    tcsetattr,
};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::console::{ask, may_ask};
use crate::domain::functions::pasted_key::{Pasted, parse_pasted};
use crate::ports::PastedKeyError;
use crate::shell::tui::terminal::can_ask_a_person;

/// A key is some hundred bytes; the buffer does not move while it is filled,
/// which would leave a copy behind.
const ROOM: usize = 64 * 1024;

const END_OF_INPUT: u8 = 0x04;
const BACKSPACE: [u8; 2] = [0x08, 0x7f];
const CLEAR_LINE: u8 = 0x15;

/// The one question for a key: `noun` is what the provider calls it, `name`
/// the source it is for and `command` what a person runs to be asked again.
pub struct KeyQuestion<'a> {
    pub noun: &'a str,
    pub name: &'a str,
    pub command: &'a str,
}

/// Whether a key can be asked for in this run.
pub fn can_ask_for_a_key() -> bool {
    can_ask_a_person() && may_ask()
}

impl KeyQuestion<'_> {
    /// Show nothing of what is typed from here on, for a person who is asked.
    pub fn hide_input(&self) -> Result<HiddenInput, PastedKeyError> {
        let hidden = can_ask_for_a_key().then(HiddenInput::start);
        // Without a terminal the person is gone.
        hidden
            .and_then(Result::ok)
            .ok_or_else(|| PastedKeyError::NobodyToAsk {
                noun: self.noun.to_owned(),
                name: self.name.to_owned(),
                command: self.command.to_owned(),
            })
    }

    pub async fn ask(&self, hidden: &HiddenInput) -> Result<Pasted, PastedKeyError> {
        let command = || self.command.to_owned();
        loop {
            let question = format!("Paste the {} for '{}' (not shown): ", self.noun, self.name);
            hidden.drop_typed();
            let typed = read_typed_line(&question).await;
            let pasted = match std::str::from_utf8(&typed) {
                Ok(text) => parse_pasted(text),
                Err(_) => Err("it is not text".to_owned()),
            };
            match pasted {
                Ok(Some(pasted)) => return Ok(pasted),
                Ok(None) => return Err(PastedKeyError::NothingPasted { command: command() }),
                Err(why) => ask(&format!("That is no {}: {why}.\n", self.noun)),
            }
        }
    }
}

/// What a person types until Enter, or nothing. The read has a thread of its
/// own, so Ctrl-C ends the run.
async fn read_typed_line(question: &str) -> Zeroizing<Vec<u8>> {
    ask(question);
    let (sender, typed) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(read_typed());
    });
    let typed = typed.await.expect("the thread sends what it read");
    // The Enter was not shown either.
    ask("\n");
    typed
}

fn read_typed() -> Zeroizing<Vec<u8>> {
    let mut typed = Zeroizing::new(Vec::with_capacity(ROOM));
    let mut chunk = Zeroizing::new([0; 4096]);
    loop {
        // Not through `Stdin`, whose buffer would keep a copy.
        match rustix::io::read(std::io::stdin(), chunk.as_mut_slice()) {
            Ok(0) => return typed,
            Ok(length) => {
                if edit(&mut typed, &chunk[..length]) {
                    return typed;
                }
            }
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return typed,
        }
    }
}

/// Apply `keys` to `typed`; whether they end the answer. A line end does once
/// all that came with it is taken: a paste may start with one, and what
/// follows one is a mistake to name and no key to take the start of.
fn edit(typed: &mut Vec<u8>, keys: &[u8]) -> bool {
    let mut ended = false;
    for &key in keys {
        match key {
            END_OF_INPUT => return true,
            CLEAR_LINE => typed.clear(),
            _ if BACKSPACE.contains(&key) => {
                // The bytes of a character after its first one.
                while typed.pop().is_some_and(|byte| byte & 0xc0 == 0x80) {}
            }
            _ => {
                ended |= matches!(key, b'\n' | b'\r');
                typed.push(key);
            }
        }
    }
    ended
}

/// The terminal shows nothing of what is typed until this is dropped.
pub struct HiddenInput {
    stdin: Stdin,
    /// How it was.
    before: Termios,
}

impl HiddenInput {
    fn start() -> rustix::io::Result<Self> {
        let stdin = std::io::stdin();
        let before = tcgetattr(stdin.as_fd())?;
        let mut hidden = before.clone();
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
        tcsetattr(stdin.as_fd(), OptionalActions::Now, &hidden)?;
        Ok(Self { stdin, before })
    }

    /// What was typed before a question is no answer to it.
    fn drop_typed(&self) {
        let _ = tcflush(self.stdin.as_fd(), QueueSelector::IFlush);
    }
}

impl Drop for HiddenInput {
    fn drop(&mut self) {
        let _ = tcsetattr(self.stdin.as_fd(), OptionalActions::Flush, &self.before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(chunks: &[&str]) -> (String, bool) {
        let mut typed = Vec::new();
        let ended = chunks
            .iter()
            .any(|chunk| edit(&mut typed, chunk.as_bytes()));
        (String::from_utf8(typed).unwrap(), ended)
    }

    #[rstest::rstest]
    #[case(&["key\n"], "key\n", true)]
    #[case(&["ke", "y\r"], "key\r", true)]
    #[case(&["key"], "key", false)]
    #[case(&["\nkey\n"], "\nkey\n", true)]
    #[case(&["one\ntwo\n"], "one\ntwo\n", true)]
    #[case(&["kex\u{7f}y\u{8}y\n"], "key\n", true)]
    #[case(&["ke\u{65e5}\u{7f}y\n"], "key\n", true)]
    #[case(&["\u{7f}key\n"], "key\n", true)]
    #[case(&["wrong\u{15}key\n"], "key\n", true)]
    #[case(&["\u{4}"], "", true)]
    #[case(&["key\u{4}more"], "key", true)]
    fn the_line_is_edited_and_ends_with_its_paste(
        #[case] chunks: &[&str],
        #[case] text: &str,
        #[case] ends: bool,
    ) {
        assert_eq!(typed(chunks), (text.to_owned(), ends));
    }
}
