//! Ends a screen by a signal.

use std::process::Command;

use super::{Tui, Verification};

impl Tui {
    /// Send the process a signal, named as `kill` names it, whose default
    /// action would leave the screen, raw mode and the mouse to the shell:
    /// the terminal is given back, and the exit code is the signal's.
    pub fn end_by_signal(mut self, name: &str, exit_code: i32) -> Verification {
        let process = self.child.0.process_id().expect("the child has an id");
        let sent = Command::new("/bin/kill")
            .args(["-s", name, &process.to_string()])
            .status();
        assert!(sent.is_ok_and(|status| status.success()), "send {name}");
        self.wait_for_exit()
            .expect_mouse_captures(&[true, false])
            .expect_restored_terminal();
        let mut verification = self.exit();
        verification.expect_exit_code(exit_code);
        verification
    }
}
