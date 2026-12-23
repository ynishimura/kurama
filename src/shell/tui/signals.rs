//! Ends a screen on SIGTERM, SIGINT and SIGHUP, whose default action would
//! leave the shell the alternate screen, raw mode and a captured mouse.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::terminal::{disable_raw_mode, is_raw_mode_enabled};
use tokio::signal::unix::{SignalKind, signal};

use super::terminal::leave_screen;
use super::terminal_query::DEADLINE;

/// Give the terminal back and exit with 128 + the signal, from now until the
/// process ends: tokio does not bring the default action back, which a
/// command that a screen hands off to, a login that waits for the browser,
/// needs as well.
pub fn exit_on_signals() -> io::Result<()> {
    static LISTENING: AtomicBool = AtomicBool::new(false);
    if LISTENING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    tokio::spawn(async move {
        let signal = tokio::select! {
            _ = terminate.recv() => SignalKind::terminate(),
            _ = interrupt.recv() => SignalKind::interrupt(),
            _ = hangup.recv() => SignalKind::hangup(),
        };
        let status = 128 + signal.as_raw_value();
        std::thread::spawn(move || leave_and_exit(status));
        // Leaving takes longer only when the terminal reads nothing, and raw
        // mode ends without it.
        tokio::time::sleep(DEADLINE).await;
        let _ = disable_raw_mode();
        std::process::exit(status);
    });
    Ok(())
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
