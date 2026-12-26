//! A jq filter in a process of its own, which is kurama started again: a filter that recurses without an end or never stops takes that process with it, and kurama says so.
//!
//! The process reads a `Task` on the first line of stdin and the JSON text
//! after it, and writes one JSON document: the outputs, or why there are none.
//! It is limited in the time it computes, and ends when the kurama that started
//! it is gone.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use rustix::process::{Resource, Rlimit, getppid, getrlimit, setrlimit};
use serde::{Deserialize, Serialize};

use crate::adapters::jq::{JqFailed, run_filter};

/// The argument that makes a kurama the process of one filter.
pub const FILTER_PROCESS: &str = "__jq";

/// How long the filter of a command may compute.
const SECONDS: u64 = 5;
/// How long one may that is run while it is typed.
const PREVIEW_SECONDS: u64 = 1;
/// For a filter that recurses deep and ends. Only what is used is taken.
const STACK_BYTES: usize = 512 * 1024 * 1024;

type Outcome = Result<Vec<String>, String>;

#[derive(Serialize, Deserialize)]
struct Task {
    filter: String,
    max_outputs: Option<usize>,
    seconds: u64,
}

/// Every output of `filter` on JSON text, one line each: strings raw, other
/// values as compact JSON (like `jq -r` for strings and `jq -c` otherwise).
pub fn filter_json(filter: &str, text: &[u8]) -> Result<Vec<String>, JqFailed> {
    let task = Task {
        filter: filter.to_owned(),
        max_outputs: None,
        seconds: SECONDS,
    };
    let (mut process, pipes) = FilterProcess::start(&task).map_err(JqFailed)?;
    let answer = pipes.exchange(&task, text);
    process.outcome(answer).map_err(JqFailed)
}

/// A filter at work beside the caller. Dropping it ends its process.
pub struct RunningFilter {
    process: FilterProcess,
    answer: mpsc::Receiver<Option<Outcome>>,
}

impl RunningFilter {
    /// `done` runs once `poll` has the outcome.
    pub fn start(
        filter: String,
        text: Arc<[u8]>,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let task = Task {
            filter,
            max_outputs: None,
            seconds: SECONDS,
        };
        Self::start_task(task, text, done)
    }

    /// The first `max_outputs` of a filter that is still being typed.
    pub fn start_preview(
        filter: String,
        text: Arc<[u8]>,
        max_outputs: usize,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let task = Task {
            filter,
            max_outputs: Some(max_outputs),
            seconds: PREVIEW_SECONDS,
        };
        Self::start_task(task, text, done)
    }

    fn start_task(
        task: Task,
        text: Arc<[u8]>,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Self, String> {
        let (process, pipes) = FilterProcess::start(&task)?;
        let (sender, answer) = mpsc::channel();
        std::thread::spawn(move || {
            // Nobody waits for a filter that was dropped.
            let _ = sender.send(pipes.exchange(&task, &text));
            done();
        });
        Ok(Self { process, answer })
    }

    /// The outcome once it is there.
    pub fn poll(&mut self) -> Option<Outcome> {
        let answer = self.answer.try_recv().ok()?;
        Some(self.process.outcome(answer))
    }
}

struct FilterProcess {
    child: Child,
    seconds: u64,
}

struct Pipes {
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl Pipes {
    /// Give the process its input and read what it answers, `None` where it
    /// ended without. It reads all of the one before it writes the other.
    fn exchange(self, task: &Task, text: &[u8]) -> Option<Outcome> {
        let Self {
            mut stdin,
            mut stdout,
        } = self;
        let mut line = serde_json::to_vec(task).expect("a task is JSON");
        line.push(b'\n');
        // How the process ended says more than that it took no more input.
        let _ = stdin.write_all(&line).and_then(|()| stdin.write_all(text));
        drop(stdin);
        let mut answer = Vec::new();
        stdout.read_to_end(&mut answer).ok()?;
        serde_json::from_slice(&answer).ok()
    }
}

impl FilterProcess {
    fn start(task: &Task) -> Result<(Self, Pipes), String> {
        let start = || {
            Command::new(std::env::current_exe()?)
                .arg(FILTER_PROCESS)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                // Ctrl-C is for the kurama that waits, and is no failure of
                // the filter.
                .process_group(0)
                .spawn()
        };
        let mut child = start().map_err(|error| format!("kurama cannot start itself: {error}"))?;
        let pipes = Pipes {
            stdin: child.stdin.take().expect("piped"),
            stdout: child.stdout.take().expect("piped"),
        };
        let seconds = task.seconds;
        Ok((Self { child, seconds }, pipes))
    }

    fn outcome(&mut self, answer: Option<Outcome>) -> Outcome {
        answer.unwrap_or_else(|| {
            // Its stdout is closed: it has ended or is about to.
            let ended = self.child.wait().map_err(|error| error.to_string())?;
            Err(describe_end(ended, self.seconds))
        })
    }
}

impl Drop for FilterProcess {
    fn drop(&mut self) {
        // Neither fails but for a process that has ended.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn describe_end(ended: ExitStatus, seconds: u64) -> String {
    match ended.code() {
        Some(libc::SIGSEGV | libc::SIGBUS) => "the filter recurses too deep".to_owned(),
        Some(libc::SIGXCPU) => format!("the filter was stopped after {seconds} s"),
        Some(libc::SIGABRT) => "the filter failed, or needs more memory than there is".to_owned(),
        _ => format!("the process of the filter was stopped ({ended})"),
    }
}

/// What a kurama started with `FILTER_PROCESS` does.
pub fn run_filter_process() {
    let work = || {
        let mut input = Vec::new();
        io::stdin().read_to_end(&mut input)?;
        let end = input.iter().position(|byte| *byte == b'\n').unwrap_or(0);
        let task: Task = serde_json::from_slice(&input[..end])?;
        limit_computing(task.seconds)?;
        let outcome = run_filter(&task.filter, &input[end..], task.max_outputs);
        serde_json::to_writer(io::stdout().lock(), &outcome)?;
        io::stdout().flush()
    };
    exit_on_fatal_signals();
    std::thread::spawn(exit_without_a_parent);
    let run = std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(work)
        .expect("a thread starts");
    // A value longer than an address can be makes the thread panic, as a defect
    // of jaq does, and one that is only too long for this computer aborts.
    if run.join().is_err() {
        std::process::exit(libc::SIGABRT);
    }
}

/// Nobody reads the answer of a kurama that is gone, whatever ended it.
fn exit_without_a_parent() {
    let parent = getppid();
    while getppid() == parent {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::process::exit(1);
}

fn limit_computing(seconds: u64) -> io::Result<()> {
    let maximum = getrlimit(Resource::Cpu).maximum;
    let current = Some(maximum.map_or(seconds, |maximum| maximum.min(seconds)));
    Ok(setrlimit(Resource::Cpu, Rlimit { current, maximum })?)
}

/// End with the number of the signal of a stack, a time or a memory that is used
/// up. Else a system can write a file of what the process had in its memory.
fn exit_on_fatal_signals() {
    extern "C" fn end(signal: libc::c_int) {
        // SAFETY: `_exit` is allowed in a signal handler.
        unsafe { libc::_exit(signal) }
    }
    for signal in [libc::SIGSEGV, libc::SIGBUS, libc::SIGXCPU, libc::SIGABRT] {
        // SAFETY: a zeroed `sigaction` is a valid one, and the handler runs on
        // the stack that std gives each thread for a signal like this.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = end as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_ONSTACK;
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}
