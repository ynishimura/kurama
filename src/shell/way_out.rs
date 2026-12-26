//! The one way out of the process, whether the command came to its end or
//! SIGINT, SIGTERM or SIGHUP stopped it.
//!
//! 1. The command's future is dropped, which puts in order what it holds: the
//!    terminal, temporary files, `op` and `session-manager-plugin`.
//! 2. What takes the network to close (`adapters::closing`) gets a moment.
//! 3. Nothing waits for a blocking thread, such as one that looks a host name
//!    up: the system does not let go of it.
//!
//! A stopped process then dies of the signal, which also ends the loop of a
//! shell that ran it. A command `exec` runs has replaced kurama and is out of
//! all this, once `give_signals_back` has seen that none came before it.

use std::mem::MaybeUninit;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;

use crossterm::terminal::{disable_raw_mode, is_raw_mode_enabled};
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Notify, mpsc};

use crate::adapters::closing::wait_for_closings;
use crate::shell::audit;
use crate::shell::tui::terminal_query;

/// For step 2, and for the tasks of the runtime to be dropped in step 3:
/// together less than a second, which is how long a quit may take.
const CLOSING: Duration = Duration::from_millis(700);
const DROPPING: Duration = Duration::from_millis(200);
/// A command that blocks its thread, on stdin or in a system dialog, cannot
/// be dropped and is ended where it is.
const BLOCKED: Duration = Duration::from_secs(1);

/// The number of the last signal that came, 0 for none. The handler stores it
/// at once; the runtime hears of a signal when it next looks.
static ARRIVED: AtomicI32 = AtomicI32::new(0);

/// What is running is to be stopped alone.
static CAUGHT: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: Notify = Notify::const_new();

/// Run `work` and end what it started. The caller returns the code from
/// `main`; a signal ends the process here.
pub fn run_to_the_end(work: impl Future<Output = ExitCode>) -> ExitCode {
    let runtime = Runtime::new().expect("the runtime starts");
    let ended = runtime.block_on(async {
        let mut signals = listen_for_signals();
        let ended = tokio::select! {
            // First: Ctrl-C reaches `op` as well, whose end is no failure.
            biased;
            Some(signal) = signals.recv() => Err(signal),
            code = work => Ok(code),
        };
        wait_for_closings(CLOSING).await;
        ended
    });
    runtime.shutdown_timeout(DROPPING);
    ended.unwrap_or_else(|signal| die_of(signal))
}

/// Until `stop_catching_interrupts` SIGINT does not end the process: each
/// completes this future, also one that came before it is polled.
pub fn catch_interrupts() -> impl Future<Output = ()> {
    let interrupted = INTERRUPTED.notified();
    CAUGHT.store(true, Ordering::SeqCst);
    interrupted
}

/// SIGINT ends the process again.
pub fn stop_catching_interrupts() {
    CAUGHT.store(false, Ordering::SeqCst);
}

/// Ends what is running and leaves nothing for what runs next.
fn interrupt() {
    INTERRUPTED.notify_waiters();
}

/// Run `work`, which SIGINT ends in place of the process: `None` then. The
/// home screen is back that way from a command it left for.
pub async fn until_interrupted<T>(work: impl Future<Output = T>) -> Option<T> {
    let interrupted = catch_interrupts();
    let ended = tokio::select! {
        biased;
        () = interrupted => None,
        done = work => Some(done),
    };
    stop_catching_interrupts();
    ended
}

/// For exec(2), which no listener outlives: a signal from now on ends the
/// process by itself, and one that came before ends it here.
pub fn give_signals_back() {
    for kind in ending_signals() {
        // SAFETY: a valid signal number and its default action.
        unsafe { libc::signal(kind.as_raw_value(), libc::SIG_DFL) };
    }
    die_if_signalled();
}

fn die_if_signalled() {
    match ARRIVED.load(Ordering::SeqCst) {
        0 => {}
        signal => die_of(SignalKind::from_raw(signal)),
    }
}

/// Runs in the signal handler, where storing a number is allowed.
extern "C" fn note_arrival(signal: libc::c_int) {
    ARRIVED.store(signal, Ordering::SeqCst);
}

/// What ends kurama, but for what its caller had ignored.
fn ending_signals() -> impl Iterator<Item = SignalKind> {
    [
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::hangup(),
    ]
    .into_iter()
    .filter(|kind| !is_ignored(*kind))
}

/// The first signal that ends the process, from now on.
fn listen_for_signals() -> mpsc::UnboundedReceiver<SignalKind> {
    let (sender, signals) = mpsc::unbounded_channel();
    for kind in ending_signals() {
        // SAFETY: the handler only stores to an atomic. The one tokio installs
        // over it calls it first.
        unsafe {
            let note_arrival = note_arrival as extern "C" fn(libc::c_int);
            libc::signal(kind.as_raw_value(), note_arrival as libc::sighandler_t);
        }
        let mut arriving = signal(kind).expect("a listener can be installed");
        let sender = sender.clone();
        tokio::spawn(async move {
            loop {
                arriving.recv().await;
                if kind != SignalKind::interrupt() || !CAUGHT.load(Ordering::SeqCst) {
                    break;
                }
                interrupt();
            }
            let _ = sender.send(kind);
            let limit = match is_raw_mode_enabled() {
                // Leaving the screen can take as long as its terminal does.
                Ok(true) => terminal_query::DEADLINE,
                _ => BLOCKED,
            };
            tokio::time::sleep(limit).await;
            let _ = disable_raw_mode();
            die_of(kind);
        });
    }
    // One that came before tokio listened for it.
    die_if_signalled();
    signals
}

/// Whether the caller had the signal ignored, as `nohup` does and a script
/// for its background jobs: it stays so, for kurama and for what it `exec`s.
fn is_ignored(kind: SignalKind) -> bool {
    let mut action = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: with no new action given, sigaction only writes the current one
    // to the pointer, which is valid for the call.
    let read =
        unsafe { libc::sigaction(kind.as_raw_value(), std::ptr::null(), action.as_mut_ptr()) };
    // SAFETY: sigaction succeeded, so it initialized the action.
    read == 0 && unsafe { action.assume_init() }.sa_sigaction == libc::SIG_IGN
}

fn die_of(signal: SignalKind) -> ! {
    let signal = signal.as_raw_value();
    let code = 128 + signal;
    audit::finish(u8::try_from(code).ok(), None);
    // SAFETY: both take a valid signal number, and the default action of the
    // signals that lead here ends the process.
    unsafe {
        libc::signal(signal, libc::SIG_DFL);
        libc::raise(signal);
    }
    // The first process of a container is not ended by its own signal.
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ctrl-C is pressed twice, or while a thread is blocked: what comes after
    /// must run.
    #[tokio::test]
    async fn an_interrupt_ends_what_runs_and_nothing_after_it() {
        let interrupted_twice = async {
            interrupt();
            interrupt();
            std::future::pending::<()>().await;
        };
        assert_eq!(until_interrupted(interrupted_twice).await, None);
        interrupt();
        assert_eq!(until_interrupted(async { 1 }).await, Some(1));
    }
}
