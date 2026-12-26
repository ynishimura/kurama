use super::*;

fn every() -> Vec<String> {
    TOOL_NAMES.map(str::to_owned).to_vec()
}

fn args(run: &ToolRun) -> Vec<&str> {
    run.args.iter().map(String::as_str).collect()
}

fn tool_run(name: &str, arguments: &Value, access: &Access) -> Result<ToolRun, String> {
    super::tool_run(name, &arguments.to_string(), access)
}

#[test]
fn a_notification_is_not_answered_and_a_bad_line_is_a_parse_error() {
    assert_eq!(
        read_message(
            br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            &every(),
            &Access::open(),
        ),
        Incoming::Nothing
    );
    assert_eq!(
        read_message(
            br#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
            &every(),
            &Access::open()
        ),
        Incoming::Nothing
    );
    for line in [&b"{not json"[..], b"{\"id\":1,\"method\":\"\xff\"}"] {
        let Incoming::Answer(answer) = read_message(line, &every(), &Access::open()) else {
            panic!("a parse error is answered");
        };
        assert_eq!(answer["error"]["code"], -32700);
        assert_eq!(answer["id"], Value::Null);
    }
    let Incoming::Answer(answer) = read_message(
        br#"{"jsonrpc":"2.0","id":7,"method":"x"}"#,
        &every(),
        &Access::open(),
    ) else {
        panic!("an unknown method is answered");
    };
    assert_eq!(answer["error"]["code"], -32601);
    assert_eq!(answer["id"], 7);
}

#[test]
fn initialize_answers_the_version_asked_for_when_it_is_spoken() {
    let answer = |asked: &str| {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{asked}"}}}}"#
        );
        match read_message(line.as_bytes(), &every(), &Access::open()) {
            Incoming::Answer(answer) => answer["result"]["protocolVersion"].clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(answer("2024-11-05"), "2024-11-05");
    assert_eq!(answer("1999-01-01"), PROTOCOL_VERSIONS[0]);
}

#[test]
fn every_listed_tool_has_a_command_line() {
    let tools = tools(&every());
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    #[cfg(feature = "analytics")]
    assert_eq!(names, TOOL_NAMES);
    #[cfg(not(feature = "analytics"))]
    {
        assert_eq!(names.len(), TOOL_NAMES.len() - 1);
        assert!(!names.contains(&"query_data"));
        let call = json!({"id": 1, "method": "tools/call", "params": {
            "name": "query_data", "arguments": {"request": {"operation": "tables"}}
        }});
        assert!(matches!(
            read_message(call.to_string().as_bytes(), &every(), &Access::open()),
            Incoming::Refused { .. }
        ));
    }
    let request = json!({"operation": "query", "args": {"sql": "SELECT 1"}});
    for name in names {
        let arguments = match name {
            "ready" | "list_apis" | "obsidian_files" => json!({}),
            "list_operations" => json!({"api": "a", "query": "q"}),
            "describe_operation" => json!({"api": "a", "operation": "o"}),
            "call_api" => json!({"api": "a", "target": "/t"}),
            "query_data" => json!({"request": request}),
            "query_db" => json!({"database": "d", "request": request}),
            "obsidian_search" => json!({"query": "q"}),
            "obsidian_read" => json!({"path": "Wiki/a.md"}),
            "diagnose_execution" => json!({"arn": "execution"}),
            other => panic!("{other} has no arguments here"),
        };
        let run = tool_run(name, &arguments, &Access::open());
        assert!(run.is_ok(), "{name}: {run:?}");
    }
    assert_eq!(
        tool_run("exec", &json!({}), &Access::open()),
        Err("no tool exec".into())
    );
    let vault_readers: Vec<&str> = TOOL_NAMES
        .into_iter()
        .filter(|tool| reads_obsidian(tool))
        .collect();
    assert_eq!(
        vault_readers,
        ["obsidian_search", "obsidian_read", "obsidian_files"]
    );
}

#[test]
fn a_tool_left_out_is_neither_listed_nor_run() {
    let exposed = ["call_api".to_owned(), "list_operations".to_owned()];
    let listed = tools(&exposed);
    let names: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["list_operations", "call_api"]);
    let line = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"ready","arguments":{}}}"#;
    let Incoming::Refused { answer, .. } = read_message(line.as_bytes(), &exposed, &Access::open())
    else {
        panic!("refused before running");
    };
    assert_eq!(answer["result"]["isError"], true);
    assert_eq!(answer["result"]["content"][0]["text"], "no tool ready");
    let line = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"call_api","arguments":{"api":"a","target":"/t"}}}"#;
    assert!(matches!(
        read_message(line.as_bytes(), &exposed, &Access::open()),
        Incoming::Call { .. }
    ));
}

#[test]
fn every_agent_value_stays_a_value_and_never_becomes_an_option() {
    let run = tool_run(
        "call_api",
        &json!({
            "api": "--insecure", "target": "-v", "method": "-k",
            "params": {"id": 42, "input": {"a": [1]}, "none": null, "q": "--insecure"},
            "sample": 2, "shape": true,
            "body": {"name": "x"}
        }),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(
        args(&run),
        [
            "api",
            "--include",
            "--method=-k",
            "--param=id=42",
            "--param=input={\"a\":[1]}",
            "--param=q=--insecure",
            "--shape",
            "--sample=2",
            "--data=@-",
            "--",
            "--insecure",
            "-v"
        ]
    );
    assert_eq!(run.stdin.as_deref(), Some(r#"{"name":"x"}"#));
    let run = tool_run(
        "describe_operation",
        &json!({"api": "-x", "operation": "-y"}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["api", "--schema", "--", "-x", "-y"]);
    let run = tool_run(
        "list_operations",
        &json!({"api": "p", "query": "-z"}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["api", "--ops=-z", "--json", "--", "p"]);
    let run = tool_run(
        "query_db",
        &json!({"database": "-d", "request": {"operation": "tables"}}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["db", "--request", "-", "--json", "--", "-d"]);
    assert_eq!(run.stdin.as_deref(), Some(r#"{"operation":"tables"}"#));
}

#[test]
fn an_obsidian_value_stays_a_value_after_the_separator() {
    let run = tool_run(
        "obsidian_search",
        &json!({"query": "--insecure x eval code=1", "path": "-Wiki", "limit": 3}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(
        args(&run),
        [
            "obsidian",
            "search",
            "--json",
            "--path=-Wiki",
            "--limit=3",
            "--",
            "--insecure x eval code=1"
        ]
    );
    let run = tool_run("obsidian_read", &json!({"path": "-v"}), &Access::open()).unwrap();
    assert_eq!(args(&run), ["obsidian", "read", "--json", "--", "-v"]);
    let run = tool_run("obsidian_files", &json!({}), &Access::open()).unwrap();
    assert_eq!(args(&run), ["obsidian", "files", "--json"]);
    let run = tool_run(
        "obsidian_files",
        &json!({"folder": "Wiki"}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["obsidian", "files", "--json", "--", "Wiki"]);
    assert_eq!(
        tool_run(
            "obsidian_search",
            &json!({"query": "q", "limit": "3"}),
            &Access::open()
        ),
        Err("obsidian_search: `limit` is a non-negative integer".into())
    );
    let run = tool_run(
        "obsidian_search",
        &json!({"query": "q", "limit": null}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["obsidian", "search", "--json", "--", "q"]);
}

#[test]
fn query_is_percent_encoded_onto_the_target() {
    let run = tool_run(
        "call_api",
        &json!({
            "api": "a", "target": "/functions/?MaxItems=50",
            "query": {"Marker": "ab+c/d==", "n": 2, "-x": "--insecure"}
        }),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(
        args(&run),
        [
            "api",
            "--include",
            "--",
            "a",
            "/functions/?MaxItems=50&Marker=ab%2Bc%2Fd%3D%3D&n=2&-x=--insecure"
        ]
    );
    let run = tool_run(
        "call_api",
        &json!({"api": "a", "target": "GET /tasks", "query": {"cursor": "x y"}}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run)[4], "GET /tasks?cursor=x+y");
    assert_eq!(
        tool_run(
            "call_api",
            &json!({"api": "a", "target": "/t", "query": {"k": {"nested": 1}}}),
            &Access::open(),
        ),
        Err("call_api: `query.k` is a string, a number or a boolean".into())
    );
    // An id can hold a slash, as those of GitHub do.
    let operation = json!({"api": "a", "target": "issues/list", "query": {"q": 1, "n": null}});
    assert_eq!(
        tool_run("call_api", &operation, &Access::open()),
        Err("call_api: `query` goes with a path, which starts with `/`; give the parameters of operation issues/list in `params`".into())
    );
}

#[test]
fn a_string_body_is_sent_as_it_is_and_no_body_reads_no_stdin() {
    let run = tool_run(
        "call_api",
        &json!({"api": "a", "target": "/t", "body": "plain text"}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(run.stdin.as_deref(), Some("plain text"));
    let run = tool_run(
        "call_api",
        &json!({"api": "a", "target": "/t"}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(args(&run), ["api", "--include", "--", "a", "/t"]);
    assert_eq!(run.stdin, None);
}

/// A double has no place for the digits of an id or for the last zero of a price.
#[test]
fn a_number_of_a_call_goes_out_as_the_client_wrote_it() {
    let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"call_api","arguments":{
        "api": "a", "target": "/t",
        "params": {"id": 1234567890123456789012345, "input": {"price": 1.10}, "name": "\u0061b"},
        "query": {"z": 18446744073709551616, "a": 1.10},
        "body": {"id": 1234567890123456789012345, "prices": [1.10, 1e2]}
    }}}"#;
    let Incoming::Call { run, .. } = read_message(line.as_bytes(), &every(), &Access::open())
    else {
        panic!("the call runs");
    };
    assert_eq!(
        args(&run),
        [
            "api",
            "--include",
            "--param=id=1234567890123456789012345",
            "--param=input={\"price\": 1.10}",
            "--param=name=ab",
            "--data=@-",
            "--",
            "a",
            "/t?z=18446744073709551616&a=1.10"
        ]
    );
    assert_eq!(
        run.stdin.as_deref(),
        Some(r#"{"id": 1234567890123456789012345, "prices": [1.10, 1e2]}"#)
    );
}

/// The last of two equal names is the one that is checked and the one that is sent.
#[test]
fn a_call_sends_the_values_that_were_checked() {
    let call = |written: &str| super::tool_run("call_api", written, &Access::open());
    let run = call(
        r#"{"api": "a", "target": "/t", "method": "GET", "method": "PUT",
            "params": {"b": [1], "a": 1.10, "b": 2.50, "gone": 1, "gone": null},
            "query": {"z": 1, "z": 2}, "body": "x", "body": [1.10], "shape": false}"#,
    )
    .unwrap();
    assert_eq!(
        args(&run),
        [
            "api",
            "--include",
            "--method=PUT",
            "--param=a=1.10",
            "--param=b=2.50",
            "--data=@-",
            "--",
            "a",
            "/t?z=2"
        ]
    );
    assert_eq!(run.stdin.as_deref(), Some("[1.10]"));
    assert_eq!(
        call(r#"{"api": "a", "target": "/t", "query": {"z": 1, "z": [1]}}"#),
        Err("call_api: `query.z` is a string, a number or a boolean".into())
    );
    for unreadable in [
        r#"{"api": "a""#,
        r#"{"api": "a", "target": "/t", "query": {"$serde_json::private::RawValue": "{\"z\":1}"}}"#,
    ] {
        let refused = call(unreadable).unwrap_err();
        assert!(refused.starts_with("call_api: "), "{refused}");
    }
    // Read as the name of a tool, but as no list of arguments.
    let nested = r#"{"id": 1, "method": "tools/call", "params":
        {"$serde_json::private::RawValue": "{\"name\": \"call_api\"}"}}"#;
    let Incoming::Refused { answer, .. } =
        read_message(nested.as_bytes(), &every(), &Access::open())
    else {
        panic!("{nested} is refused");
    };
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("tools/call: "), "{text}");
}

#[test]
fn the_read_tools_refuse_a_write_and_a_missing_argument() {
    let db = tool_run(
        "query_db",
        &json!({"database": "d", "request": {"operation": "execute", "args": {}}}),
        &Access::open(),
    );
    assert_eq!(
        db,
        Err("query_db is read only: execute is not offered over MCP".into())
    );
    let data = tool_run(
        "query_data",
        &json!({"request": {"operation": "query", "args": {"sql": "SELECT 1", "export": "x.csv"}}}),
        &Access::open(),
    );
    assert_eq!(
        data,
        Err("query_data is read only: export is not offered over MCP".into())
    );
    let data = tool_run(
        "query_data",
        &json!({"workspace": "lake", "request": {"operation": "tables"}}),
        &Access::open(),
    )
    .unwrap();
    assert_eq!(
        args(&data),
        ["data", "--request", "-", "--json", "--", "lake"]
    );
    assert_eq!(
        tool_run("call_api", &json!({"api": "a"}), &Access::open()),
        Err("call_api: `target` is a required string".into())
    );
    assert_eq!(
        tool_run(
            "query_db",
            &json!({"database": "d", "request": "SELECT 1"}),
            &Access::open()
        ),
        Err("query_db: `request` is an object, not text that holds one".into())
    );
}

#[test]
fn an_unrecognized_tool_name_never_becomes_an_audit_label() {
    let msg = json!({"id":1, "method":"tools/call", "params":{"name":"PRIVATE_NAME"}});
    assert!(matches!(
        read_message(msg.to_string().as_bytes(), &every(), &Access::open()),
        Incoming::Refused {
            tool: "unknown",
            ..
        }
    ));
}

/// The `id` comes back as it was sent, a number or a string, and the result as
/// it was written.
#[test]
fn call_result_is_one_answer_with_the_digits_of_its_result() {
    for id in [json!(7), json!("a\"b")] {
        let sent = call_result(&id, r#"{"rows":[[42.00]]}"#);
        assert!(sent.ends_with(r#","result":{"rows":[[42.00]]}}"#), "{sent}");
        let answer: Value = serde_json::from_str(&sent).unwrap();
        assert_eq!((&answer["jsonrpc"], &answer["id"]), (&json!("2.0"), &id));
    }
}

#[test]
fn a_refused_call_is_answered_as_a_tool_error_not_a_protocol_error() {
    let line = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"query_db","arguments":{}}}"#;
    let Incoming::Refused { answer, .. } = read_message(line.as_bytes(), &every(), &Access::open())
    else {
        panic!("refused before running");
    };
    assert_eq!(answer["id"], 3);
    assert_eq!(answer["result"]["isError"], true);
}

#[test]
fn a_call_names_its_tool_and_runs_only_what_the_access_admits() {
    use crate::domain::functions::mcp_access::Named;
    let access = Access {
        apis: Named::Only(vec!["pets".into()]),
        databases: Named::Only(vec!["app".into()]),
        max_rows: Some(50),
        ..Access::open()
    };
    let call = |name: &str, arguments: Value| {
        let message = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        });
        read_message(message.to_string().as_bytes(), &every(), &access)
    };
    let Incoming::Call { tool, run, .. } =
        call("call_api", json!({"api": "pets", "target": "/pets"}))
    else {
        panic!("a listed API is called");
    };
    assert_eq!(tool, "call_api");
    assert_eq!(args(&run), ["api", "--include", "--", "pets", "/pets"]);
    for (name, arguments) in [
        ("call_api", json!({"api": "private", "target": "/x"})),
        ("list_operations", json!({"api": "private"})),
        (
            "describe_operation",
            json!({"api": "private", "operation": "o"}),
        ),
        (
            "query_db",
            json!({"database": "/Users/me/Library/Messages/chat.db",
                   "request": {"operation": "tables"}}),
        ),
    ] {
        let Incoming::Refused { answer, .. } = call(name, arguments) else {
            panic!("{name} runs nothing for a section the lists leave out");
        };
        assert_eq!(answer["result"]["isError"], true, "{name}");
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("is not one [mcp]"), "{text}");
    }
    // The operator's row limit goes into the request the command reads.
    let Incoming::Call { run, .. } = call(
        "query_db",
        json!({"database": "app", "request": {"operation": "query",
               "args": {"sql": "SELECT 1", "max_rows": 100000}}}),
    ) else {
        panic!("a listed database is queried");
    };
    let request: Value = serde_json::from_str(run.stdin.as_deref().unwrap()).unwrap();
    assert_eq!(request["args"]["max_rows"], 50);
    assert_eq!(request["args"]["sql"], "SELECT 1");
}

#[test]
fn a_tool_left_out_answers_as_no_tool_whatever_its_arguments_are() {
    let exposed = ["call_api".to_owned()];
    for arguments in [json!({}), json!({"database": "app", "request": {}})] {
        let message = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "query_db", "arguments": arguments}
        });
        let Incoming::Refused { answer, .. } =
            read_message(message.to_string().as_bytes(), &exposed, &Access::open())
        else {
            panic!("refused before running");
        };
        assert_eq!(answer["result"]["content"][0]["text"], "no tool query_db");
    }
}
