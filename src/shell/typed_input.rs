//! Reads the answer to a question of the command line: a key, an MFA code or a choice.
//!
//! The read has a thread of its own, so Ctrl-C ends the run. Where that leads
//! back to the home screen the thread is gone a moment later, and takes none
//! of the keys that are for the screen.

use std::ops::ControlFlow;
use std::os::fd::AsFd;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::termios::{QueueSelector, tcflush};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

use crate::console::ask;

/// An answer is some hundred bytes; the buffer does not move while it is
/// filled, which would leave a copy behind.
const ROOM: usize = 64 * 1024;

/// How long a question that was given up can wait for a key yet.
const A_MOMENT: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 50_000_000,
};

/// What `parse` makes of all that was typed since the question, once it needs
/// no more keys: the answer, or `None` where the person ended it without one.
/// So is it when the input ends or cannot be read, whatever was typed by then:
/// the start of a key is no key.
pub async fn read_typed<T: Send + 'static>(
    parse: fn(&[u8]) -> ControlFlow<Option<T>>,
) -> Option<T> {
    let (sender, answer) = oneshot::channel();
    std::thread::spawn(move || {
        let answer = read_answer(&std::io::stdin(), parse, || sender.is_closed());
        let _ = sender.send(answer);
    });
    answer.await.expect("the thread sends what it read")
}

/// What was typed before a question is no answer to it.
pub fn drop_typed() {
    let _ = tcflush(std::io::stdin(), QueueSelector::IFlush);
}

/// The line the person types, which the terminal shows; `None` when they end
/// the input or the terminal cannot be read.
pub async fn read_line() -> Option<String> {
    let line = read_typed(|typed| match typed.ends_with(b"\n") {
        true => ControlFlow::Break(Some(String::from_utf8_lossy(typed).into_owned())),
        false => ControlFlow::Continue(()),
    })
    .await;
    if line.is_none() {
        // No Enter ended the question's line.
        ask("\n");
    }
    line
}

fn read_answer<T>(
    input: &impl AsFd,
    parse: fn(&[u8]) -> ControlFlow<Option<T>>,
    is_given_up: impl Fn() -> bool,
) -> Option<T> {
    let mut typed = Zeroizing::new(Vec::with_capacity(ROOM));
    let mut chunk = Zeroizing::new([0; 4096]);
    loop {
        let ready = poll(&mut [PollFd::new(input, PollFlags::IN)], Some(&A_MOMENT));
        // The keys are for someone else now.
        if is_given_up() {
            return None;
        }
        if matches!(ready, Ok(0) | Err(Errno::INTR)) {
            continue;
        }
        // Not through `Stdin`, whose buffer would keep a copy.
        match rustix::io::read(input, chunk.as_mut_slice()) {
            Ok(length) if length > 0 => typed.extend_from_slice(&chunk[..length]),
            Err(Errno::INTR) => {}
            Ok(_) | Err(_) => return None,
        }
        if let ControlFlow::Break(answer) = parse(&typed) {
            return answer;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn an_answer_is_what_was_typed_before_enter_and_never_before_the_end() {
        for (typed, expected) in [("key\n", Some(4)), ("ke", None), ("", None)] {
            let (input, mut terminal) = std::io::pipe().unwrap();
            terminal.write_all(typed.as_bytes()).unwrap();
            drop(terminal);
            let parse = |typed: &[u8]| match typed.ends_with(b"\n") {
                true => ControlFlow::Break(Some(typed.len())),
                false => ControlFlow::Continue(()),
            };
            assert_eq!(read_answer(&input, parse, || false), expected, "{typed:?}");
        }
    }
}
