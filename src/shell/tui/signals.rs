//! Ends a screen on SIGTERM, SIGINT and SIGHUP, whose default action would
//! leave the shell the alternate screen, raw mode and a captured mouse.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossterm::terminal::{disable_raw_mode, is_raw_mode_enabled};
use tokio::signal::unix::{Signal, SignalKind, signal};

use super::terminal::leave_screen;

/// Leaving the screen takes longer only when the terminal reads nothing.
const LONGEST_LEAVE: Duration = Duration::from_secs(1);

/// Give the terminal back and exit with 128 + the signal, from now until the
/// process ends: tokio does not bring the default action back, which a
/// command that a screen hands off to, a login that waits for the browser,
/// needs as well.
pub fn exit_on_signals() -> io::Result<()> {
    static LISTENING: AtomicBool = AtomicBool::new(false);
    if LISTENING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let mut signals = EndingSignals {
        terminate: signal(SignalKind::terminate())?,
        interrupt: signal(SignalKind::interrupt())?,
        hangup: signal(SignalKind::hangup())?,
    };
    tokio::spawn(async move {
        let status = signals.next_status().await;
        std::thread::spawn(move || leave_and_exit(status));
        tokio::select! {
            _ = signals.next_status() => {}
            () = tokio::time::sleep(LONGEST_LEAVE) => {}
        }
        // The one step that the terminal need not read.
        let _ = disable_raw_mode();
        std::process::exit(status);
    });
    Ok(())
}

struct EndingSignals {
    terminate: Signal,
    interrupt: Signal,
    hangup: Signal,
}

impl EndingSignals {
    /// The exit status the next signal asks for.
    async fn next_status(&mut self) -> i32 {
        let signal = tokio::select! {
            _ = self.terminate.recv() => SignalKind::terminate(),
            _ = self.interrupt.recv() => SignalKind::interrupt(),
            _ = self.hangup.recv() => SignalKind::hangup(),
        };
        128 + signal.as_raw_value()
    }
}

fn leave_and_exit(status: i32) {
    // Held until the exit: no frame is drawn after the screen is left.
    let mut stdout = io::stdout().lock();
    if is_raw_mode_enabled().unwrap_or(false) {
        // After a hangup nobody is there to see it.
        let _ = leave_screen(&mut stdout, true);
    }
    std::process::exit(status);
}
