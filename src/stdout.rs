//! stdout: the data a command answers with. A pipe or a file gets it as it is. On the terminal of a person, a name or the answer of a service in it is text: what the terminal would obey is written out.
//!
//! `print!` and `println!` are this module's in the whole crate, so nothing
//! that prints has to remember it. A reader that closes the pipe, as `head`
//! does, has what it wanted: the rest is dropped and the command goes to its
//! end, so what it did is recorded. So it does where a write fails, on a full
//! disk for one, and `finish` says so then.

use std::fmt;
use std::io::{self, ErrorKind, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

use crate::adapters::jq::JqFailed;
use crate::adapters::jq_process::filter_json;
use crate::domain::functions::terminal_text::safe_lines;
use crate::shell::tui::terminal::stdout_is_interactive;

macro_rules! print {
    ($($arg:tt)*) => { $crate::stdout::print_text(format_args!($($arg)*)) };
}
macro_rules! println {
    ($($arg:tt)*) => { $crate::stdout::print_text(format_args!("{}\n", format_args!($($arg)*))) };
}

static CLOSED: AtomicBool = AtomicBool::new(false);
static FAILED: Mutex<Option<io::Error>> = Mutex::new(None);
/// `--jq` of this run.
static FILTER: OnceLock<String> = OnceLock::new();

pub fn print_text(text: fmt::Arguments<'_>) {
    if stdout_is_interactive() {
        write_bytes(safe_lines(&text.to_string()).as_bytes());
    } else {
        write_with(|stdout| stdout.write_fmt(text));
    }
}

/// Bytes as they are, on a terminal too.
pub fn write_bytes(bytes: &[u8]) {
    write_with(|stdout| stdout.write_all(bytes));
}

fn write_with(write: impl FnOnce(&mut io::StdoutLock<'_>) -> io::Result<()>) {
    if is_closed() {
        return;
    }
    let mut stdout = io::stdout().lock();
    if let Err(error) = write(&mut stdout).and_then(|()| stdout.flush()) {
        CLOSED.store(true, Ordering::Relaxed);
        if error.kind() != ErrorKind::BrokenPipe {
            *FAILED.lock().unwrap() = Some(error);
        }
    }
}

/// Whether stdout takes no more: its reader closed the pipe, or a write failed.
pub fn is_closed() -> bool {
    CLOSED.load(Ordering::Relaxed)
}

/// A write that failed. The command had gone to its end.
#[derive(Debug, thiserror::Error)]
#[error("stdout did not take the output")]
pub struct OutputFailed(#[source] pub io::Error);

/// The end of a run: the write that failed, if one did.
pub fn finish() -> Result<(), OutputFailed> {
    FAILED
        .lock()
        .unwrap()
        .take()
        .map_or(Ok(()), |error| Err(OutputFailed(error)))
}

/// Have `print_json` print what `filter` makes of a document.
pub fn set_filter(filter: String) {
    FILTER.set(filter).expect("a run has one --jq");
}

/// The one JSON document of a command: a line of it, or with `--jq` a line for
/// each result, a string raw.
pub fn print_json(document: &impl Serialize) -> Result<(), JqFailed> {
    print_lines(json_lines(document)?);
    Ok(())
}

/// What `print_json` prints, for a command that has a last step to take before.
pub fn json_lines(document: &impl Serialize) -> Result<Vec<String>, JqFailed> {
    let text = serde_json::to_string(document).expect("typed output serializes");
    match FILTER.get() {
        Some(filter) => filter_json(filter, text.as_bytes()),
        None => Ok(vec![text]),
    }
}

pub fn print_lines(lines: Vec<String>) {
    for line in lines {
        println!("{line}");
    }
}
