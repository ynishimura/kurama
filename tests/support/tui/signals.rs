//! Ends a screen by SIGTERM.

use std::process::Command;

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
