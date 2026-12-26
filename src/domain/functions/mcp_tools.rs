//! `kurama mcp`, pure: the tools it offers with the arguments each takes, and the check that a call has no argument its tool cannot use.
//!
//! The check reads the `inputSchema` the client was shown, so a tool cannot
//! list one form and take another. Without it an argument of a wrong name
//! or type would be left out of the command line, and the call would run as
//! if it had not been given: a filter lost, a trial turned into a write.

use serde_json::{Value, json};

/// Every tool with its description and the arguments it takes, in the
/// order `tools/list` lists them.
pub fn every_tool() -> Value {
    let name = |what: &str| json!({ "type": "string", "description": what });
    let object = |properties: Value, required: &[&str]| {
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    };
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
                            schema, limitations (kurama api API OPERATION --schema).",
            "inputSchema": object(json!({
                "api": name("[api.*] profile, or without [mcp] apis a description file"),
                "operation": name("operationId, or METHOD /path/{param}"),
            }), &["api", "operation"]),
        },
        {
            "name": "call_api",
            "description": "Send one request to an [api.*] profile with its credential and \
                            answer the {status, headers, body} envelope (kurama api --include). \
                            The [agent] policy decides which methods and paths are sent.",
            "inputSchema": object(json!({
                "api": name("[api.*] profile"),
                "target": name("operationId, /path, `METHOD /path`, or a URL on the API's origin"),
                "method": name("HTTP method; GET by default, POST with a body"),
                "params": {
                    "type": "object",
                    "description": "operation parameters, or the variables of a GraphQL operation, \
                                    name to value (-P name=value)",
                },
                "query": {
                    "type": "object",
                    "description": "query parameters appended to target, name to value, each \
                                    percent-encoded by kurama: put a paging marker or cursor here as it came",
                    "additionalProperties": { "type": ["string", "number", "boolean"] },
                },
                "body": { "description": "request body: a JSON value, sent as a form where the operation takes one, or a string with its text" },
                "shape": { "type": "boolean", "description": "answer the type of each value instead of the value" },
                "sample": { "type": "integer", "minimum": 0, "description": "cut every array of the body to its first N elements" },
            }), &["api", "target"]),
        },
        {
            "name": "query_data",
            "description": "Read local or S3 data with DuckDB: a strict request as in \
                            kurama agent data --json (kurama data --request - --json). \
                            Read only: export and args.file are refused. With [mcp] workspaces, a \
                            listed workspace and args table, columns, sql, explain and the limits only.",
            "inputSchema": object(json!({
                "workspace": name("[data.*] workspace; absent for args.from, which [mcp] workspaces does not offer"),
                "request": { "type": "object", "description": "{\"operation\": ..., \"args\": {...}}" },
            }), &["request"]),
        },
        {
            "name": "query_db",
            "description": "Read a database: a strict request as in kurama agent db --json \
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
            "inputSchema": object(json!({ "arn": name("Standard execution ARN") }), &["arn"]),
        },
    ])
}

/// Hold `arguments` to the `inputSchema` of `tool`: each name is one the
/// tool takes, and each value has the type it takes. `null` is an argument
/// left out, as clients write an optional one, and so is a `null` inside
/// `params` or `query`. A required argument that is missing is named where it
/// is read.
pub fn check_arguments(tool: &str, arguments: &Value) -> Result<(), String> {
    let tools = every_tool();
    let Some(schema) = tools
        .as_array()
        .into_iter()
        .flatten()
        .find(|listed| listed["name"] == tool)
        .map(|listed| &listed["inputSchema"])
    else {
        return Err(format!("no tool {tool}"));
    };
    let arguments = match arguments {
        Value::Null => return Ok(()),
        Value::Object(arguments) => arguments,
        _ => return Err(format!("{tool}: `arguments` is an object")),
    };
    for (name, value) in arguments {
        let Some(taken) = schema["properties"].get(name) else {
            return Err(format!("{tool} takes no `{name}`{}", names_of(schema)));
        };
        if value.is_null() {
            continue;
        }
        if !has_type(value, &taken["type"]) {
            return Err(format!("{tool}: `{name}` is {}", type_text(&taken["type"])));
        }
        let members = &taken["additionalProperties"]["type"];
        let wrong = value.as_object().and_then(|object| {
            object
                .iter()
                .find(|(_, value)| !value.is_null() && !has_type(value, members))
        });
        if let Some((member, _)) = wrong {
            return Err(format!(
                "{tool}: `{name}.{member}` is {}",
                type_text(members)
            ));
        }
    }
    Ok(())
}

/// `; it takes a, b` for the arguments a schema names.
fn names_of(schema: &Value) -> String {
    let names: Vec<&str> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
        .collect();
    if names.is_empty() {
        "; it takes no arguments".into()
    } else {
        format!("; it takes {}", names.join(", "))
    }
}

/// The type names of a schema's `type`: one, several, or none where every
/// value is taken.
fn types(wanted: &Value) -> Vec<&str> {
    match wanted {
        Value::Array(several) => several.iter().filter_map(Value::as_str).collect(),
        one => one.as_str().into_iter().collect(),
    }
}

fn has_type(value: &Value, wanted: &Value) -> bool {
    let wanted = types(wanted);
    wanted.is_empty()
        || wanted.into_iter().any(|name| match name {
            "string" => value.is_string(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            // None of the tools takes a negative one.
            "integer" => value.is_u64(),
            _ => value.is_object(),
        })
}

fn type_text(wanted: &Value) -> String {
    let named: Vec<&str> = types(wanted)
        .into_iter()
        .map(|name| match name {
            "integer" => "a non-negative integer",
            "object" => "an object, not text that holds one",
            "string" => "a string",
            "number" => "a number",
            _ => "a boolean",
        })
        .collect();
    match named.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} or {last}", before.join(", ")),
        _ => named.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_says_that_it_takes_no_other_argument() {
        for tool in every_tool().as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{tool}");
        }
    }

    /// Each row was a call made without the argument, and answered as if
    /// nothing had been left out.
    #[test]
    fn an_argument_a_tool_cannot_use_is_named_and_refused() {
        let called = |arguments: Value| {
            let mut all = json!({"api": "a", "target": "t"});
            for (name, value) in arguments.as_object().unwrap() {
                all[name] = value.clone();
            }
            check_arguments("call_api", &all).unwrap_err()
        };
        for (arguments, refusal) in [
            (
                json!({"params": "{\"status\":\"sold\"}"}),
                "call_api: `params` is an object, not text that holds one",
            ),
            (
                json!({"query": "status=sold"}),
                "call_api: `query` is an object, not text that holds one",
            ),
            (
                json!({"parameters": {"status": "sold"}}),
                "call_api takes no `parameters`; it takes api, target, method, params, query, body, shape, sample",
            ),
            (
                json!({"query": {"tags": ["a", "b"]}}),
                "call_api: `query.tags` is a string, a number or a boolean",
            ),
            (json!({"shape": "true"}), "call_api: `shape` is a boolean"),
            (
                json!({"sample": "1"}),
                "call_api: `sample` is a non-negative integer",
            ),
            (
                json!({"sample": -1}),
                "call_api: `sample` is a non-negative integer",
            ),
            (
                json!({"method": ["DELETE"]}),
                "call_api: `method` is a string",
            ),
        ] {
            assert_eq!(called(arguments), refusal);
        }
        for (tool, arguments, refusal) in [
            (
                "list_operations",
                json!({"api": "a", "query": ["search"]}),
                "list_operations: `query` is a string",
            ),
            (
                "query_data",
                json!({"workspace": ["lake"], "request": {}}),
                "query_data: `workspace` is a string",
            ),
            (
                "ready",
                json!({"api": "a"}),
                "ready takes no `api`; it takes no arguments",
            ),
            ("ready", json!("{}"), "ready: `arguments` is an object"),
            ("exec", json!({}), "no tool exec"),
        ] {
            assert_eq!(check_arguments(tool, &arguments), Err(refusal.into()));
        }
    }

    #[test]
    fn what_a_tool_takes_passes_and_null_is_an_argument_left_out() {
        for (tool, arguments) in [
            (
                "call_api",
                json!({
                    "api": "a", "target": "t", "method": null, "params": {"id": 1, "all": true, "input": {"a": [1]}},
                    "query": {"cursor": "x", "limit": null}, "body": [1, "two"], "shape": false, "sample": 0
                }),
            ),
            ("call_api", json!({"body": "plain text"})),
            ("obsidian_search", json!({"query": "q", "limit": null})),
            (
                "query_db",
                json!({"database": "d", "request": {"operation": "tables"}}),
            ),
            ("ready", json!({})),
            ("ready", Value::Null),
        ] {
            assert_eq!(check_arguments(tool, &arguments), Ok(()), "{arguments}");
        }
    }
}
