//! The audit entry of this process: opened when `api`, `exec`, `db`, `data` or `obsidian` starts, filled in as the call learns its request and status, and appended once when it ends.
//!
//! `[audit] enabled` decides whether a run is recorded: absent, only a run
//! under `KURAMA_AGENT` or a diagnosis is. The log is a record, never a requirement: an
//! entry that cannot be written is one warning on stderr, and the command's
//! own exit code stands. What an entry may hold is `AuditEntry`: the URL and
//! request values never enter it.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use crate::adapters::audit_log::{append_entry, audit_file};
use crate::adapters::config::Config;
use crate::console::progress;
use crate::domain::functions::agent_policy::diagnostic_method;
use crate::domain::functions::audit::sql_fingerprint;
use crate::domain::types::audit::AuditEntry;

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
    let entry = new_entry(call, agent_run);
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
        target: call.target.to_owned(),
        agent: agent_run,
        method: None,
        route: None,
        status: None,
        program: call.program.map(str::to_owned),
        sql_sha256: None,
        exit_code: None,
        error_code: None,
        duration_ms: 0,
        request_id: None,
        decision: None,
        caller_uid: None,
        client: None,
    }
}

/// A listener serves concurrent calls, so a decision is a standalone record.
/// Never put it in the pending slot of a CLI invocation.
pub fn record_mcp_decision(
    config: &crate::adapters::config::audit::AuditConfig,
    client: &str,
    tool: &str,
    allowed: bool,
) {
    if config.enabled == Some(false) {
        return;
    }
    let Ok(file) = audit_file() else {
        return warn();
    };
    let mut entry = new_entry(
        Call {
            command: "mcp",
            target: tool,
            program: None,
        },
        true,
    );
    entry.client = Some(client.to_owned());
    entry.decision = Some(if allowed { "allow" } else { "deny" }.to_owned());
    if append_entry(&file, &entry, config.max_bytes).is_err() {
        warn();
    }
}

/// Record the local identity and decision without the execution name.
pub fn note_diagnosis(request_id: &str, uid: u32, decision: &str) {
    with_pending(|entry| {
        entry.request_id = Some(request_id.into());
        entry.caller_uid = Some(uid);
        entry.decision = Some(decision.into());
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

/// The SQL `db` or `data` runs, kept as its fingerprint only.
pub fn note_sql(sql: &str) {
    with_pending(|entry| entry.sql_sha256 = Some(sql_fingerprint(sql)));
}

/// The status of the last response.
pub fn note_status(status: u16) {
    with_pending(|entry| entry.status = Some(status));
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

fn warn() {
    progress!(
        "# warning: the audit log could not be written. Check the state directory permissions and free space."
    );
}
