//! Ends a screen by SIGTERM.

use std::process::Command;
use std::sync::atomic::Ordering;

use super::{Tui, Verification};

impl Tui {
    /// The terminal is given back, and the exit code is the signal's.
    pub fn end_by_sigterm(mut self) -> Verification {
        self.send_sigterm()
            .wait_for_exit()
            .expect_mouse_captures(&[true, false])
            .expect_restored_terminal();
        let mut verification = self.exit();
        verification.expect_exit_code(143);
        verification
    }

    /// The same of a terminal that reads nothing any more, and so can be told
    /// nothing: the process ends all the same.
    pub fn end_unread_by_sigterm(mut self) -> Verification {
        self.reading.store(false, Ordering::SeqCst);
        // Each key is a frame, until the program waits for its write to end.
        for _ in 0..200 {
            super::write_to(&self.writer, b"\x1b[B\x1b[A").expect("write to the pty");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.send_sigterm();
        let ends = super::poll_until(super::deadline_of(super::EXIT_TIMEOUT), || self.is_ending());
        self.reading.store(true, Ordering::SeqCst);
        self.check(
            "the process ends while its terminal reads nothing",
            ends,
            "",
        );
        let mut verification = self.exit();
        verification.expect_exit_code(143);
        verification
    }

    /// It has ended, or exits: on macOS the last writer of a terminal leaves
    /// the process table once that has read everything.
    fn is_ending(&mut self) -> bool {
        let process = self.child.0.process_id().expect("the child has an id");
        let state = Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", &process.to_string()])
            .output()
            .expect("run ps");
        let state = String::from_utf8_lossy(&state.stdout).into_owned();
        state.contains(['E', 'Z']) || matches!(self.child.0.try_wait(), Ok(Some(_)))
    }

    /// Signal kurama: the process on the terminal, or the one its zsh runs.
    pub fn send_sigterm(&mut self) -> &mut Self {
        let process = self.child.0.process_id().expect("the child has an id");
        let process = process.to_string();
        let run_by_zsh = Command::new("/usr/bin/pgrep")
            .args(["-P", &process, "-x", "kurama"])
            .output()
            .expect("run pgrep");
        let run_by_zsh = String::from_utf8_lossy(&run_by_zsh.stdout).into_owned();
        let kurama = run_by_zsh.lines().next().unwrap_or(&process);
        let sent = Command::new("/bin/kill")
            .args(["-s", "TERM", kurama])
            .status();
        assert!(sent.is_ok_and(|status| status.success()), "send SIGTERM");
        self
    }
}
