//! Asks the terminal a question and reads what it sends until it has
//! answered.
//!
//! Every question ends in a status request (DSR 5). A terminal answers in
//! order, and practically every one answers that: its status report says that
//! it does not know the question, or that nothing older is on its way.

use std::io::{self, Write};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use super::theme::Rgb;

const STATUS_REQUEST: &str = "\x1b[5n";
const STATUS_REPORT: &[u8] = b"\x1b[0n";

/// Only a terminal that answers nothing is waited for this long. An answer
/// that comes later is read as keys, so it leaves time for a slow line.
pub const DEADLINE: Duration = Duration::from_secs(2);

/// Write `question` and return what arrives on stdin, in raw mode, until the
/// terminal has read it. Nothing else may read stdin meanwhile.
pub fn ask(output: &mut impl Write, question: &str) -> io::Result<Vec<u8>> {
    write!(output, "{question}{STATUS_REQUEST}")?;
    output.flush()?;
    Ok(read_answer(io::stdin()))
}

/// The terminal's background color (OSC 11), if it tells.
pub fn ask_ground(output: &mut impl Write) -> Option<Rgb> {
    parse_ground(&ask(output, "\x1b]11;?\x07").ok()?)
}

/// Read up to the status report, and not a byte further: what follows is
/// typed for whoever reads next.
fn read_answer(input: impl AsFd) -> Vec<u8> {
    let asked = Instant::now();
    let mut answer = Vec::new();
    while !answer.ends_with(STATUS_REPORT)
        && let Some(left) = DEADLINE.checked_sub(asked.elapsed())
    {
        let timeout = Timespec::try_from(left).expect("the deadline is short");
        let mut byte = [0];
        match poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&timeout)) {
            // By a signal, such as that of a resize.
            Err(Errno::INTR) => {}
            Ok(1) if rustix::io::read(&input, &mut byte) == Ok(1) => answer.push(byte[0]),
            _ => break,
        }
    }
    answer
}

/// The color in `ESC ] 11 ; rgb:RRRR/GGGG/BBBB`, or `rgba:`, from the first
/// two hex digits of each channel.
fn parse_ground(answer: &[u8]) -> Option<Rgb> {
    let answer = String::from_utf8_lossy(answer);
    let (_, channels) = answer.split_once("\x1b]11;rgb")?.1.split_once(':')?;
    let mut channels = channels
        .split('/')
        .map(|digits| u8::from_str_radix(digits.get(..2)?, 16).ok());
    Some([channels.next()??, channels.next()??, channels.next()??])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::thread::JoinHandleExt;

    #[test]
    fn what_comes_before_the_status_report_is_the_answer_and_the_rest_stays() {
        let (mut input, mut terminal) = io::pipe().unwrap();
        terminal.write_all(b"\x1b[<65;40;12Mq\x1b[0nls\r").unwrap();
        assert_eq!(read_answer(&input), b"\x1b[<65;40;12Mq\x1b[0n");
        drop(terminal);
        let mut left = String::new();
        input.read_to_string(&mut left).unwrap();
        assert_eq!(left, "ls\r");
    }

    /// A signal such as SIGWINCH interrupts `poll`, and a slow line takes
    /// its time.
    #[test]
    fn neither_a_resize_nor_a_slow_line_ends_the_wait() {
        extern "C" fn ignore(_: libc::c_int) {}
        let (input, mut terminal) = io::pipe().unwrap();
        // SAFETY: the handler does nothing.
        unsafe { libc::signal(libc::SIGWINCH, ignore as *const () as libc::sighandler_t) };
        let waiting = std::thread::spawn(move || read_answer(&input));
        std::thread::sleep(Duration::from_millis(100));
        // SAFETY: the thread is joined below, so its id is valid.
        unsafe { libc::pthread_kill(waiting.as_pthread_t(), libc::SIGWINCH) };
        std::thread::sleep(Duration::from_millis(1400));
        // Fails when nobody reads any more, as the answer then shows.
        let _ = terminal.write_all(STATUS_REPORT);
        assert_eq!(waiting.join().unwrap(), STATUS_REPORT);
    }

    #[test]
    fn a_terminal_without_an_answer_is_waited_for_until_the_deadline_or_its_end() {
        let (input, terminal) = io::pipe().unwrap();
        let started = Instant::now();
        assert!(read_answer(&input).is_empty());
        assert!(started.elapsed() >= DEADLINE);
        drop(terminal);
        let started = Instant::now();
        assert!(read_answer(&input).is_empty());
        assert!(started.elapsed() < DEADLINE);
    }

    #[test]
    fn the_ground_is_found_in_every_form_of_the_answer() {
        for answer in [
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x07\x1b[0n",
            "\x1b]11;rgb:fdfd/f6f6/e3e3\x1b\\\x1b[0n",
            "\x1b]11;rgb:fd/f6/e3\x07\x1b[0n",
            "\x1b]11;rgba:fdfd/f6f6/e3e3/8080\x07\x1b[0n",
            // Typed while the terminal answered.
            "j\x1b\x1b]11;rgb:fdfd/f6f6/e3e3\x07\x1b[B\x1b[0n",
        ] {
            let ground = parse_ground(answer.as_bytes());
            assert_eq!(ground, Some([0xFD, 0xF6, 0xE3]), "{answer:?}");
        }
        for answer in ["", "\x1b[0n", "\x1b]11;?\x07\x1b[0n", "\x1b]11;rgb:f"] {
            assert_eq!(parse_ground(answer.as_bytes()), None, "{answer:?}");
        }
    }
}
