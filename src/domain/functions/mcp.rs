//! `kurama mcp`, pure: the JSON-RPC messages it answers, the tools it lists, the kurama command line each tool call runs, and the result that call becomes.
//!
//! A tool call is never a request built here: it is one of kurama's own
//! JSON commands (`api --include`, `data --request - --json`, ...), so the
//! `[agent]` policy, the audit log and the error document are the ones the
//! command line has. Every value an agent passes goes after `--` or glued to
//! its option with `=`, so a value that starts with `-` can never become an
//! option such as `--insecure`. Which sections a call may name is
//! `mcp_access`; what of the command's answer reaches the client is
//! `mcp_answer`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};

use super::mcp_access::Access;
use super::mcp_answer::failure;
use super::mcp_tools::{check_arguments, every_tool};
use super::parameter_value::Properties;

/// The protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// The kurama command line one tool call runs, and what it reads on stdin.
#[derive(Debug, PartialEq)]
pub struct ToolRun {
    pub args: Vec<String>,
    pub stdin: Option<String>,
}

/// What one incoming line asks for.
#[derive(Debug, PartialEq)]
pub enum Incoming {
    /// A notification, or a response: nothing is answered.
    Nothing,
    /// The answer is known without running anything.
    Answer(Value),
    /// A tools/call rejected before dispatch. Only a known tool name can be logged.
    Refused { tool: &'static str, answer: Value },
    /// Run `tool`, then answer `id` with what `mcp_answer` permits of it.
    Call {
        id: Value,
        tool: String,
        run: ToolRun,
    },
}

/// Every tool this server can offer, in the order `tools/list` lists them;
/// `[mcp] tools` names a subset.
pub const TOOL_NAMES: [&str; 11] = [
    "ready",
    "list_apis",
    "list_operations",
    "describe_operation",
    "call_api",
    "query_data",
    "query_db",
    "obsidian_search",
    "obsidian_read",
    "obsidian_files",
    "diagnose_execution",
];

/// The tools that read the `[obsidian]` vault: offered only when it is
/// configured.
pub fn reads_obsidian(tool: &str) -> bool {
    tool.starts_with("obsidian_")
}

/// Read one JSON-RPC message, whichever transport carried it. `exposed` names
/// the tools offered and `access` the sections they may name.
pub fn read_message(line: &[u8], exposed: &[String], access: &Access) -> Incoming {
    let text = std::str::from_utf8(line).unwrap_or_default();
    match serde_json::from_str(text) {
        Ok(message) => read_parsed(&message, text, exposed, access),
        Err(_) => Incoming::Answer(error(Value::Null, -32700, "the line is not JSON")),
    }
}

/// [`read_message`] for a `text` that is already parsed.
pub(super) fn read_parsed(
    message: &Value,
    text: &str,
    exposed: &[String],
    access: &Access,
) -> Incoming {
    let method = message.get("method").and_then(Value::as_str);
    let (Some(id), Some(method)) = (message.get("id").cloned(), method) else {
        return match method {
            Some(_) => Incoming::Nothing,
            None if message.get("id").is_some() => Incoming::Nothing,
            None => Incoming::Answer(error(Value::Null, -32600, "not a JSON-RPC request")),
        };
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => Incoming::Answer(result(id, initialize(&params))),
        "ping" => Incoming::Answer(result(id, json!({}))),
        "tools/list" => Incoming::Answer(result(id, json!({ "tools": tools(exposed) }))),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            // A tool left out answers as one that does not exist, whatever
            // its arguments were.
            let run = if exposes(exposed, name) {
                written_arguments(text).and_then(|arguments| tool_run(name, arguments, access))
            } else {
                Err(format!("no tool {name}"))
            };
            match run {
                Ok(run) => Incoming::Call {
                    id,
                    tool: name.to_owned(),
                    run,
                },
                Err(message) => Incoming::Refused {
                    tool: TOOL_NAMES
                        .into_iter()
                        .find(|known| *known == name)
                        .unwrap_or("unknown"),
                    answer: result(id, failure(&message)),
                },
            }
        }
        _ => Incoming::Answer(error(id, -32601, &format!("no method {method}"))),
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = PROTOCOL_VERSIONS
        .into_iter()
        .find(|version| Some(*version) == asked)
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "kurama", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Every call runs as an agent's (KURAMA_AGENT): the [agent] policy \
                         applies and the audit log records it. A failure is kurama's JSON \
                         error document; when a person has to act, its next_actions say what \
                         they run.",
    })
}

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The answer to the tools/call `id`, from what `mcp_answer` wrote.
pub fn call_result(id: &Value, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#)
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn exposes(exposed: &[String], name: &str) -> bool {
    (cfg!(feature = "analytics") || name != "query_data") && exposed.iter().any(|tool| tool == name)
}

/// The tools `tools/list` answers with: those `exposed` names.
pub fn tools(exposed: &[String]) -> Value {
    let Value::Array(all) = every_tool() else {
        unreachable!("the tools are an array")
    };
    all.into_iter()
        .filter(|tool| {
            tool["name"]
                .as_str()
                .is_some_and(|name| exposes(exposed, name))
        })
        .collect()
}

/// The members of a JSON object as the client wrote them: a number has every
/// digit there, and in a [`Value`] those of a double.
type Members<'a> = BTreeMap<String, &'a RawValue>;

fn parsed<'a, T: Deserialize<'a>>(name: &str, written: &'a str) -> Result<T, String> {
    serde_json::from_str(written).map_err(|error| format!("{name}: {error}"))
}

/// The JSON of the arguments in the text of a tools/call.
fn written_arguments(message: &str) -> Result<&str, String> {
    let message: Members = parsed("tools/call", message)?;
    let params = message.get("params").map_or("{}", |params| params.get());
    let params: Members = parsed("tools/call", params)?;
    let arguments = params.get("arguments");
    Ok(arguments.map_or("{}", |arguments| arguments.get()))
}

/// The kurama command line of a tool call, or why it is refused. `written` is
/// the JSON of its arguments. A query's request runs under the row and byte
/// limits of `access`.
pub fn tool_run(name: &str, written: &str, access: &Access) -> Result<ToolRun, String> {
    let arguments = &parsed(name, written)?;
    check_arguments(name, arguments)?;
    access.check(name, arguments)?;
    let text = |key: &str| -> Result<String, String> {
        match arguments.get(key) {
            Some(Value::String(value)) if !value.is_empty() => Ok(value.clone()),
            _ => Err(format!("{name}: `{key}` is a required string")),
        }
    };
    let optional = |key: &str| arguments.get(key).and_then(Value::as_str);
    let run = |args: Vec<String>| ToolRun { args, stdin: None };
    let owned = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
    Ok(match name {
        "ready" => run(owned(&["status", "--ready", "--json"])),
        "list_apis" => run(owned(&["status", "--only", "api", "--json"])),
        "list_operations" => {
            let ops = match optional("query") {
                Some(query) => format!("--ops={query}"),
                None => "--ops".into(),
            };
            run(vec![
                "api".into(),
                ops,
                "--json".into(),
                "--".into(),
                text("api")?,
            ])
        }
        "describe_operation" => run(vec![
            "api".into(),
            "--schema".into(),
            "--".into(),
            text("api")?,
            text("operation")?,
        ]),
        "call_api" => {
            let (target, api) = (text("target")?, text("api")?);
            call_api(api, target, &parsed(name, written)?)?
        }
        "query_data" => {
            let request = read_request(name, arguments, access, "export", |request| {
                request
                    .pointer("/args/export")
                    .is_some_and(|v| !v.is_null())
            })?;
            let mut args = owned(&["data", "--request", "-", "--json"]);
            if let Some(workspace) = optional("workspace") {
                args.extend(["--".into(), workspace.to_owned()]);
            }
            ToolRun {
                args,
                stdin: Some(request),
            }
        }
        "query_db" => {
            let database = text("database")?;
            let request = read_request(name, arguments, access, "execute", |request| {
                request.get("operation").and_then(Value::as_str) == Some("execute")
            })?;
            let mut args = owned(&["db", "--request", "-", "--json", "--"]);
            args.push(database);
            ToolRun {
                args,
                stdin: Some(request),
            }
        }
        "obsidian_search" => {
            let mut args = owned(&["obsidian", "search", "--json"]);
            if let Some(path) = optional("path") {
                args.push(format!("--path={path}"));
            }
            // The range is the command line's.
            if let Some(limit) = arguments.get("limit").and_then(Value::as_u64) {
                args.push(format!("--limit={limit}"));
            }
            args.extend(["--".into(), text("query")?]);
            run(args)
        }
        "diagnose_execution" => run(owned(&["diagnose", "--json", "--", &text("arn")?])),
        "obsidian_read" => {
            let mut args = owned(&["obsidian", "read", "--json", "--"]);
            args.push(text("path")?);
            run(args)
        }
        "obsidian_files" => {
            let mut args = owned(&["obsidian", "files", "--json"]);
            if let Some(folder) = optional("folder") {
                args.extend(["--".into(), folder.to_owned()]);
            }
            run(args)
        }
        _ => return Err(format!("no tool {name}")),
    })
}

/// The command line of a `call_api` whose arguments are checked, from the
/// arguments as they are written.
fn call_api(api: String, target: String, given: &Members) -> Result<ToolRun, String> {
    let value = |name: &str| given.get(name).and_then(|value| sent_text(value));
    let values = |name: &str| sent_values(given.get(name).map_or("null", |values| values.get()));
    let mut args = vec!["api".to_owned(), "--include".to_owned()];
    if let Some(method) = value("method") {
        args.push(format!("--method={method}"));
    }
    for (name, value) in values("params")? {
        args.push(format!("--param={name}={value}"));
    }
    if value("shape").as_deref() == Some("true") {
        args.push("--shape".into());
    }
    if let Some(sample) = value("sample") {
        args.push(format!("--sample={sample}"));
    }
    let stdin = value("body");
    if stdin.is_some() {
        args.push("--data=@-".into());
    }
    let target = with_query(target, &values("query")?)?;
    args.extend(["--".into(), api, target]);
    Ok(ToolRun { args, stdin })
}

/// A string without its quotes, and anything else as the client wrote it.
/// `null` is a value left out.
fn sent_text(value: &RawValue) -> Option<String> {
    let written = value.get();
    (written != "null")
        .then(|| serde_json::from_str(written).unwrap_or_else(|_| written.to_owned()))
}

/// The values of an object, or of `null`, by name and in its order. Of two with
/// one name the last is sent, which is the one a [`Value`] has.
fn sent_values(written: &str) -> Result<Vec<(String, String)>, String> {
    let Some(Properties(mut values)) = parsed("call_api", written)? else {
        return Ok(Vec::new());
    };
    let mut names = BTreeSet::new();
    values.reverse();
    values.retain(|(name, _)| names.insert(name.clone()));
    values.reverse();
    Ok(values
        .into_iter()
        .filter_map(|(name, value)| Some((name, sent_text(&value)?)))
        .collect())
}

/// `target` with the `query` argument appended, each value percent-encoded
/// the way `-P` encodes a query parameter: a paging marker such as
/// `ab+c/d==` reaches the API intact, which a model writing it into the
/// target by hand does not manage.
fn with_query(target: String, query: &[(String, String)]) -> Result<String, String> {
    if query.is_empty() {
        return Ok(target);
    }
    let pairs = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(query)
        .finish();
    let is_path = |part: &str| part.starts_with('/') || part.contains("://");
    if !target.split_whitespace().any(is_path) {
        return Err(format!(
            "call_api: `query` goes with a path, which starts with `/`; give the parameters of operation {target} in `params`"
        ));
    }
    let joiner = if target.contains('?') { '&' } else { '?' };
    Ok(format!("{target}{joiner}{pairs}"))
}

/// The `request` argument as the JSON a `--request -` reads, held to the
/// limits of `access`, unless it asks for the write a read-only tool
/// refuses.
fn read_request(
    name: &str,
    arguments: &Value,
    access: &Access,
    write: &str,
    writes: impl Fn(&Value) -> bool,
) -> Result<String, String> {
    let request = arguments
        .get("request")
        .filter(|request| !request.is_null())
        .ok_or_else(|| format!("{name}: `request` is a required object"))?;
    if writes(request) {
        return Err(format!(
            "{name} is read only: {write} is not offered over MCP"
        ));
    }
    Ok(access.bound_request(request.clone()).to_string())
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
