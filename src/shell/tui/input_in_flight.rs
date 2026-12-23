//! Drops what is still on its way from the terminal when a screen gives it
//! back: mouse reports sent until the terminal knew that the mouse is
//! released, and the answer to `ground_query`. The shell or `$EDITOR` would
//! read them as typed text.
//!
//! A terminal answers in the order it was told and asked, so the answer to a
//! status request says that nothing older is to come.

use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// The status request (DSR 5), to be written after the last thing told.
pub const STATUS_REQUEST: &str = "\x1b[5n";
const STATUS_REPORT: [u8; 4] = *b"\x1b[0n";

/// A terminal that answers nothing is waited for this long.
const LONGEST_WAIT: Duration = Duration::from_millis(500);

/// Read `input`, in raw mode, up to the answer to `STATUS_REQUEST`, and not a
/// byte further: what follows is typed for whoever reads next.
pub fn drop_until_status_report(input: impl AsFd) {
    let asked = Instant::now();
    let mut last = [0; STATUS_REPORT.len()];
    while last != STATUS_REPORT
        && let Some(left) = LONGEST_WAIT.checked_sub(asked.elapsed())
    {
        let timeout = Timespec::try_from(left).expect("the wait is short");
        let mut byte = [0];
        let arrived = poll(&mut [PollFd::new(&input, PollFlags::IN)], Some(&timeout));
        if arrived != Ok(1) || rustix::io::read(&input, &mut byte) != Ok(1) {
            return;
        }
        last.rotate_left(1);
        last[STATUS_REPORT.len() - 1] = byte[0];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read, Write};

    #[test]
    fn everything_up_to_the_status_report_is_dropped_and_nothing_after_it() {
        let (mut input, mut terminal) = io::pipe().unwrap();
        terminal
            .write_all(b"\x1b[<65;40;12M\x1b]11;rgb:fdfd/f6f6/e3e3\x07\x1b[?62;22cq\x1b[0nls\r")
            .unwrap();
        drop_until_status_report(&input);
        drop(terminal);
        let mut left = String::new();
        input.read_to_string(&mut left).unwrap();
        assert_eq!(left, "ls\r");
    }

    #[test]
    fn a_terminal_that_answers_nothing_or_is_gone_is_not_waited_for_long() {
        let (input, terminal) = io::pipe().unwrap();
        let started = Instant::now();
        drop_until_status_report(&input);
        assert!(started.elapsed() >= LONGEST_WAIT);
        drop(terminal);
        let started = Instant::now();
        drop_until_status_report(&input);
        assert!(started.elapsed() < LONGEST_WAIT);
    }
}
