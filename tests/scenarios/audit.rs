//! Runtime verification scenarios of the `audit` feature that compare one
//! entry of the log with another: what a tools/call of `kurama mcp` leaves in
//! it. The other scenarios of the feature are TOML cases under
//! `tests/cases/audit/`.

use crate::support::{ApiFake, Scenario, run};
use serde_json::{Value, json};

const CONFIG: &str = r#"
[mcp]
tools = ["list_apis", "call_api", "query_db"]
call_timeout = {seconds}

[api.pets]
base_url = "{server}/api"
"#;

const CALL_GET: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"call_api","arguments":{"api":"pets","target":"/pet/findByStatus?status=available"},"_meta":{"call_id":"forged-meta"}}}"#;
const CALL_POST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"call_api","arguments":{"api":"pets","target":"/pet","body":{"name":"x"}}}}"#;
const CALL_UNKNOWN: &str = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"rm -rf /private","arguments":{}}}"#;
const CALL_FILE: &str = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"query_db","arguments":{"database":"/private/x.sqlite3","request":{"operation":"tables"}}}}"#;
const CALL_LIST: &str = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_apis","arguments":{}}}"#;

/// An allowed call, one its command's `[agent]` policy refuses, one the server
/// refuses, one of a file by its path and one whose command leaves no entry: what belongs together has
/// the same id, and no id is the client's or the environment's.
#[test]
fn audit_mcp_decision_and_outcome_share_an_id() {
    let mut v = run(Scenario::new(
        "audit_mcp_decision_and_outcome_share_an_id",
        "audit",
        &["mcp"],
    )
    .with_extra_config(&CONFIG.replace("{seconds}", "60"))
    .with_env("KURAMA_MCP_CALL_ID", "forged-env")
    .with_stdin([CALL_GET, CALL_POST, CALL_UNKNOWN, CALL_FILE, CALL_LIST, ""].join("\n"))
    .then_run(&["audit", "--json"]));
    v.expect_exit_code(0);
    let log = v.observed.runs[1].stdout.clone();
    let document: Value = serde_json::from_str(&log).unwrap();
    let entries = document["entries"].as_array().unwrap();
    let id = |index: usize| entries[index]["call_id"].as_str().unwrap_or_default();
    let rows: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!([
                entry["command"],
                entry["target"],
                entry["decision"],
                entry["exit_code"]
            ])
        })
        .collect();
    let expected = [
        json!(["mcp", "call_api", "allow", null]),
        json!(["api", "pets", null, 0]),
        json!(["mcp", "call_api", "allow", null]),
        json!(["api", "pets", null, 3]),
        json!(["mcp", "unknown", "deny", null]),
        json!(["mcp", "query_db", "allow", null]),
        json!(["db", "ad-hoc", null, 2]),
        json!(["mcp", "list_apis", "allow", null]),
    ];
    v.check(
        "each call has its decision, then the entry of its command",
        rows == expected,
        &log,
    );
    v.check(
        "a decision and its command share an id, and no two calls do",
        rows == expected
            && id(0).starts_with("mcp-")
            && id(0) == id(1)
            && id(2) == id(3)
            && id(5) == id(6)
            && std::collections::BTreeSet::from([id(0), id(2), id(4), id(5), id(7)]).len() == 5,
        &log,
    )
    .check(
        "neither the caller's id nor a value of the request is recorded",
        !["forged", "findByStatus", "private"]
            .iter()
            .any(|text| log.contains(text)),
        &log,
    );
    v.finish();
}

/// The API answers after three seconds and the call ends after one: the log
/// says so by itself, as the command that was stopped may not have.
#[test]
fn audit_records_a_call_stopped_at_its_deadline() {
    let mut v = run(Scenario::new(
        "audit_records_a_call_stopped_at_its_deadline",
        "audit",
        &["mcp"],
    )
    .with_extra_config(&CONFIG.replace("{seconds}", "1"))
    .api(ApiFake::Slow)
    .with_stdin(format!("{CALL_GET}\n"))
    .then_run(&["audit", "--json"]));
    v.expect_exit_code(0);
    let log = v.observed.runs[1].stdout.clone();
    let document: Value = serde_json::from_str(&log).unwrap();
    let calls: Vec<&Value> = document["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["command"] == "mcp")
        .collect();
    let [allowed, stopped] = calls.as_slice() else {
        panic!("an allowed call and its end were expected:\n{log}");
    };
    v.check(
        "the call was allowed, then interrupted at its deadline",
        allowed["decision"] == "allow"
            && stopped["decision"] == "interrupted"
            && stopped["target"] == "call_api"
            && stopped["duration_ms"].as_u64() >= Some(1000)
            && allowed["call_id"].is_string()
            && allowed["call_id"] == stopped["call_id"],
        &log,
    );
    v.finish();
}
