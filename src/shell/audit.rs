//! The audit entry of this process: opened when a command starts that uses a connection (`contract` in `cli/command.rs`), filled in as the call learns its request and status, and appended once when it ends.
//!
//! `[audit] enabled` decides whether a run is recorded: absent, only a run
//! under `KURAMA_AGENT` or a diagnosis is. The log is a record, never a requirement: an
//! entry that cannot be written is one warning on stderr, and the command's
//! own exit code stands. What an entry may hold is `AuditEntry`: the URL and
//! request values never enter it.
//!
//! `kurama mcp` serves many calls and runs each as a command with an entry of
//! its own: what it decides about them is an [`McpCall`], never the pending
//! entry of the process.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::adapters::audit_log::{append_entry, audit_file};
use crate::adapters::config::Config;
use crate::adapters::config::audit::AuditConfig;
use crate::console::progress;
use crate::domain::functions::agent_policy::diagnostic_method;
use crate::domain::functions::audit::{cut_name, sql_fingerprint, target_text};
use crate::domain::types::approval::Answer;
use crate::domain::types::audit::{AuditEntry, Decision};

/// What `begin` knows, completed by the `note_*` calls.
struct Pending {
    entry: AuditEntry,
    started: Instant,
    file: PathBuf,
    max_bytes: u64,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

fn with_pending(update: impl FnOnce(&mut AuditEntry)) {
    if let Some(pending) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        update(&mut pending.entry);
    }
}

/// What one command is, for its entry.
pub struct Call<'a> {
    pub command: &'static str,
    pub target: &'a str,
    pub program: Option<&'a str>,
}

/// Open the entry of this run when `[audit]` records it.
pub fn begin(call: Call<'_>, config: &Config, agent_run: bool) {
    if !config
        .audit
        .enabled
        .unwrap_or(agent_run || call.command == "diagnose")
    {
        return;
    }
    let file = match audit_file() {
        Ok(file) => file,
        Err(_) => return warn(),
    };
    let is_section = match call.command {
        "api" => config.api.contains_key(call.target),
        "db" => config.db.contains_key(call.target),
        "data" => config.data.contains_key(call.target),
        "s3" => config.s3.contains_key(call.target),
        "token" => config.auth.contains_key(call.target),
        _ => true,
    };
    let call = Call {
        target: target_text(call.target, is_section, agent_run),
        ..call
    };
    let entry = AuditEntry {
        call_id: std::env::var(MCP_CALL_ENV).ok(),
        ..new_entry(call, agent_run)
    };
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pending {
        entry,
        started: Instant::now(),
        file,
        max_bytes: config.audit.max_bytes,
    });
}

fn new_entry(call: Call<'_>, agent_run: bool) -> AuditEntry {
    AuditEntry {
        time: crate::adapters::clock::now(),
        command: call.command.to_owned(),
        target: cut_name(call.target).to_owned(),
        agent: agent_run,
        method: None,
        route: None,
        status: None,
        program: call.program.map(|program| cut_name(program).to_owned()),
        sql_sha256: None,
        exit_code: None,
        error_code: None,
        duration_ms: 0,
        request_id: None,
        decision: None,
        caller_uid: None,
        client: None,
        call_id: None,
        approval: None,
    }
}

/// Where a command that `kurama mcp` starts finds the id of its call.
pub const MCP_CALL_ENV: &str = "KURAMA_MCP_CALL_ID";

/// A `tools/call` that `kurama mcp` let through. Dropped before it is
/// `answered`, however that came about, it is recorded as interrupted.
pub struct McpCall {
    log: AuditConfig,
    entry: AuditEntry,
    started: Instant,
    answered: bool,
}

impl McpCall {
    pub fn allow(log: &AuditConfig, client: Option<&str>, tool: &str) -> Self {
        let call = Self {
            log: log.clone(),
            entry: decided(Decision::Allow, client, tool),
            started: Instant::now(),
            answered: false,
        };
        record(log, &call.entry);
        call
    }

    /// For [`MCP_CALL_ENV`].
    pub fn id(&self) -> &str {
        self.entry.call_id.as_deref().unwrap_or_default()
    }

    /// Its command ended, and how is for an entry of its own to say.
    pub fn answered(mut self) {
        self.answered = true;
    }
}

impl Drop for McpCall {
    fn drop(&mut self) {
        if !self.answered {
            self.entry.time = crate::adapters::clock::now();
            self.entry.decision = Some(Decision::Interrupted);
            self.entry.duration_ms = self.started.elapsed().as_millis() as u64;
            record(&self.log, &self.entry);
        }
    }
}

/// A `tools/call` that `kurama mcp` refused, with nothing run.
pub fn record_mcp_refusal(log: &AuditConfig, client: Option<&str>, tool: &str) {
    record(log, &decided(Decision::Deny, client, tool));
}

fn decided(decision: Decision, client: Option<&str>, tool: &str) -> AuditEntry {
    static CALLS: AtomicU64 = AtomicU64::new(1);
    let entry = new_entry(
        Call {
            command: "mcp",
            target: tool,
            program: None,
        },
        true,
    );
    AuditEntry {
        call_id: Some(format!(
            "mcp-{}-{}-{}",
            std::process::id(),
            entry.time.unix_micros(),
            CALLS.fetch_add(1, Ordering::Relaxed)
        )),
        client: client.map(str::to_owned),
        decision: Some(decision),
        ..entry
    }
}

/// An MCP call is an agent's, so only `enabled = false` leaves it out. The
/// warning is printed past the console, which `kurama mcp` silences on stdio.
fn record(log: &AuditConfig, entry: &AuditEntry) {
    if log.enabled == Some(false) {
        return;
    }
    let written = audit_file().is_ok_and(|file| append_entry(&file, entry, log.max_bytes).is_ok());
    if !written {
        let _ = writeln!(std::io::stderr(), "{NOT_WRITTEN}");
    }
}

/// Record the local identity and decision without the execution name.
pub fn note_diagnosis(request_id: &str, uid: u32, decision: Decision) {
    with_pending(|entry| {
        entry.request_id = Some(request_id.into());
        entry.caller_uid = Some(uid);
        entry.decision = Some(decision);
    });
}

/// Record a method and, when available, the route from the API description.
/// Plain requests have no template and keep only the method.
pub fn note_request(method: &str, route: Option<&str>) {
    with_pending(|entry| {
        entry.method = Some(diagnostic_method(method).to_owned());
        entry.route = route
            .filter(|route| route.starts_with('/') && !route.contains(['?', '#']))
            .map(str::to_owned);
    });
}

/// What came of asking the person about the call. A yes stays: what it was for
/// may have been sent when a later request is refused.
pub fn note_approval(answer: Answer) {
    with_pending(|entry| {
        if entry.approval != Some(Answer::Yes) {
            entry.approval = Some(answer);
        }
    });
}

/// The SQL `db` or `data` runs, kept as its fingerprint only.
pub fn note_sql(sql: &str) {
    with_pending(|entry| entry.sql_sha256 = Some(sql_fingerprint(sql)));
}

/// The status of the last response.
pub fn note_status(status: u16) {
    with_pending(|entry| entry.status = Some(status));
}

/// The request so far connected the provider first: the command, which the
/// entry is about, has yet to send its own.
pub fn forget_request() {
    with_pending(|entry| {
        entry.method = None;
        entry.route = None;
        entry.status = None;
    });
}

/// Append the entry with the exit code the process ends with (`None` when
/// kurama is about to replace itself with an `exec` command) and the code of
/// the error it failed with.
pub fn finish(exit_code: Option<u8>, error_code: Option<&str>) {
    let Some(mut pending) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    pending.entry.exit_code = exit_code;
    pending.entry.error_code = error_code.map(str::to_owned);
    pending.entry.duration_ms = pending.started.elapsed().as_millis() as u64;
    if append_entry(&pending.file, &pending.entry, pending.max_bytes).is_err() {
        warn();
    }
}

const NOT_WRITTEN: &str = "# warning: the audit log could not be written. Check the state directory permissions and free space.";

fn warn() {
    progress!("{NOT_WRITTEN}");
}
