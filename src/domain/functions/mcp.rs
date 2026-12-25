//! `kurama mcp`, pure: the JSON-RPC messages it answers, the tools it lists, the kurama command line each tool call runs, and the result that call becomes.
//!
//! A tool call is never a request built here: it is one of kurama's own
//! JSON commands (`api --json`, `data --request - --json`, ...), so the
//! `[agent]` policy, the audit log and the error document are the ones the
//! command line has. Every value an agent passes goes after `--` or glued to
//! its option with `=`, so a value that starts with `-` can never become an
//! option such as `--confirm`. Which sections a call may name is
//! `mcp_access`; what of the command's answer reaches the client is
//! `mcp_answer`.

use serde_json::{Value, json};

use super::mcp_access::Access;
use super::mcp_answer::failure;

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

/// Read one line of the stdio transport. `exposed` names the tools offered
/// and `access` the sections they may name.
pub fn read_message(line: &str, exposed: &[String], access: &Access) -> Incoming {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Incoming::Answer(error(Value::Null, -32700, "the line is not JSON"));
    };
    read_value(&message, exposed, access)
}

/// Read one JSON-RPC message, whichever transport carried it.
pub fn read_value(message: &Value, exposed: &[String], access: &Access) -> Incoming {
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
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            // A tool left out answers as one that does not exist, whatever
            // its arguments were.
            let run = if exposes(exposed, name) {
                access
                    .check(name, &arguments)
                    .and_then(|()| tool_run(name, &arguments, access))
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

fn every_tool() -> Value {
    let name = |what: &str| json!({ "type": "string", "description": what });
    let object = |properties: Value, required: &[&str]| json!({ "type": "object", "properties": properties, "required": required });
    json!([
        {
            "name": "ready",
            "description": "Whether each AWS profile, [auth.*], [api.*] and [db.*] can be used \
                            right now, and what a person has to run when not (kurama status --ready --json); \
                            with [mcp] lists, the listed [api.*] and [db.*] only.",
            "inputSchema": object(json!({}), &[]),
        },
        {
            "name": "list_apis",
            "description": "The configured [api.*] profiles: name, base_url, description, \
                            credential state (kurama status --only api --json).",
            "inputSchema": object(json!({}), &[]),
        },
        {
            "name": "list_operations",
            "description": "The operations of an API's OpenAPI description, those matching \
                            query when given (kurama api API --ops --json).",
            "inputSchema": object(json!({
                "api": name("[api.*] profile, or without [mcp] apis a description file"),
                "query": name("words the operationId, path or summary contains"),
            }), &["api"]),
        },
        {
            "name": "describe_operation",
            "description": "The machine-readable contract of one operation: parameters, body \
                            schema, limitations (kurama api API --schema OPERATION).",
            "inputSchema": object(json!({
                "api": name("[api.*] profile, or without [mcp] apis a description file"),
                "operation": name("operationId, or METHOD /path/{param}"),
            }), &["api", "operation"]),
        },
        {
            "name": "call_api",
            "description": "Send one request to an [api.*] profile with its credential and \
                            answer the {status, headers, body} envelope (kurama api --json). \
                            The [agent] policy decides which methods and paths are sent.",
            "inputSchema": object(json!({
                "api": name("[api.*] profile"),
                "target": name("operationId, /path, `METHOD /path`, or a URL on the API's origin"),
                "method": name("HTTP method; GET by default, POST with a body"),
                "params": {
                    "type": "object",
                    "description": "operation parameters, name to value (-P name=value)",
                    "additionalProperties": { "type": ["string", "number", "boolean"] },
                },
                "query": {
                    "type": "object",
                    "description": "query parameters appended to target, name to value, each \
                                    percent-encoded by kurama: put a paging marker or cursor here as it came",
                    "additionalProperties": { "type": ["string", "number", "boolean"] },
                },
                "body": { "description": "request body: a JSON value, or a string sent as it is" },
                "shape": { "type": "boolean", "description": "answer the type of each value instead of the value" },
                "sample": { "type": "integer", "minimum": 0, "description": "cut every array of the body to its first N elements" },
            }), &["api", "target"]),
        },
        {
            "name": "query_data",
            "description": "Read local or S3 data with DuckDB: a strict request as in \
                            kurama agent --kind data --json (kurama data --request - --json). \
                            Read only: export and args.file are refused. With [mcp] workspaces, a \
                            listed workspace and args table, columns, sql, explain and the limits only.",
            "inputSchema": object(json!({
                "workspace": name("[data.*] workspace; absent for args.from, which [mcp] workspaces does not offer"),
                "request": { "type": "object", "description": "{\"operation\": ..., \"args\": {...}}" },
            }), &["request"]),
        },
        {
            "name": "query_db",
            "description": "Read a database: a strict request as in kurama agent --kind db --json \
                            (kurama db DATABASE --request - --json). Read only: execute and \
                            args.file are refused.",
            "inputSchema": object(json!({
                "database": name("[db.*] section, or without [mcp] databases a SQLite file"),
                "request": { "type": "object", "description": "{\"operation\": ..., \"args\": {...}}" },
            }), &["database", "request"]),
        },
        {
            "name": "obsidian_search",
            "description": "Search the [obsidian] vault's allowed folders: each matching line with \
                            its note path and line number (kurama obsidian search --json). Read only.",
            "inputSchema": object(json!({
                "query": name("text to search for"),
                "path": name("an allowed folder, or one inside it; every allowed folder when absent"),
                "limit": { "type": "integer", "minimum": 1, "description": "notes per folder searched (default 20)" },
            }), &["query"]),
        },
        {
            "name": "obsidian_read",
            "description": "Read one note of the [obsidian] vault inside its allowed folders: \
                            {path, content, truncated} (kurama obsidian read --json). Read only.",
            "inputSchema": object(json!({
                "path": name("the note's path from the vault root, such as Wiki/kurama.md"),
            }), &["path"]),
        },
        {
            "name": "obsidian_files",
            "description": "List the notes of the [obsidian] vault's allowed folders \
                            (kurama obsidian files --json). Read only.",
            "inputSchema": object(json!({
                "folder": name("an allowed folder, or one inside it; every allowed folder when absent"),
            }), &[]),
        },
        {
            "name": "diagnose_execution",
            "description": "Read one allowed failed Step Functions execution. Return linked state evidence without payloads.",
            "inputSchema": {"type":"object", "properties":{"arn":name("Standard execution ARN")},
                "required":["arn"], "additionalProperties":false},
        },
    ])
}

/// The kurama command line of a tool call, or why it is refused. A query's
/// request runs under the row and byte limits of `access`.
pub fn tool_run(name: &str, arguments: &Value, access: &Access) -> Result<ToolRun, String> {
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
            format!("--schema={}", text("operation")?),
            "--".into(),
            text("api")?,
        ]),
        "call_api" => {
            let target = with_query(text("target")?, arguments.get("query"))?;
            call_api(arguments, text("api")?, target)?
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
            // Absent and null alike; the range is the command line's.
            if let Some(limit) = arguments.get("limit").filter(|limit| !limit.is_null()) {
                let limit = limit
                    .as_u64()
                    .ok_or_else(|| format!("{name}: `limit` is a non-negative integer"))?;
                args.push(format!("--limit={limit}"));
            }
            args.extend(["--".into(), text("query")?]);
            run(args)
        }
        "diagnose_execution" => {
            let arn = text("arn")?;
            if arguments.as_object().is_none_or(|args| args.len() != 1) {
                return Err("diagnose_execution takes only arn".into());
            }
            run(vec!["diagnose".into(), "--json".into(), "--".into(), arn])
        }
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

fn call_api(arguments: &Value, api: String, target: String) -> Result<ToolRun, String> {
    let mut args = vec!["api".to_owned(), "--json".to_owned()];
    if let Some(method) = arguments.get("method").and_then(Value::as_str) {
        args.push(format!("--method={method}"));
    }
    if let Some(params) = arguments.get("params").and_then(Value::as_object) {
        for (key, value) in params {
            let value = match value {
                Value::String(value) => value.clone(),
                other => other.to_string(),
            };
            args.push(format!("--param={key}={value}"));
        }
    }
    if arguments.get("shape").and_then(Value::as_bool) == Some(true) {
        args.push("--shape".into());
    }
    if let Some(sample) = arguments.get("sample").and_then(Value::as_u64) {
        args.push(format!("--sample={sample}"));
    }
    let stdin = match arguments.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(body)) => Some(body.clone()),
        Some(body) => Some(body.to_string()),
    };
    if stdin.is_some() {
        args.push("--data=@-".into());
    }
    args.extend(["--".into(), api, target]);
    Ok(ToolRun { args, stdin })
}

/// `target` with the `query` argument appended, each value percent-encoded
/// the way `-P` encodes a query parameter: a paging marker such as
/// `ab+c/d==` reaches the API intact, which a model writing it into the
/// target by hand does not manage.
fn with_query(target: String, query: Option<&Value>) -> Result<String, String> {
    let Some(Value::Object(query)) = query else {
        return Ok(target);
    };
    let mut pairs = url::form_urlencoded::Serializer::new(String::new());
    for (name, value) in query {
        let value = match value {
            Value::String(value) => value.clone(),
            Value::Number(_) | Value::Bool(_) => value.to_string(),
            _ => return Err("call_api: `query` values are strings, numbers or booleans".into()),
        };
        pairs.append_pair(name, &value);
    }
    let pairs = pairs.finish();
    if pairs.is_empty() {
        return Ok(target);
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
        .filter(|request| request.is_object())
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
