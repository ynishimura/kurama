//! Ends a screen by SIGTERM, and reads how a signal ended one.

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus};

use super::{Tui, Verification};

/// The exit code; 128 + the signal, as a shell has it, for a process that one
/// ended.
pub(super) fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .expect("a process ends with a code or by a signal")
}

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
        let process = self.child.0.id().to_string();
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
