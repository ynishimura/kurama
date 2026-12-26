use super::*;
use crate::domain::functions::mcp_access::Named;

#[test]
fn diagnosis_excludes_new_fields_from_both_representations() {
    let answer = ok(
        "diagnose_execution",
        &Access::open(),
        &json!({
            "state":"Charge", "event_ids":[6,5], "cause":"PRIVATE_CAUSE",
            "unknown":{"credentials":"PRIVATE_CREDENTIALS"}, "status":{"token":"PRIVATE_NESTED"}
        }),
    );
    assert_one_document(&answer);
    assert_eq!(
        answer["structuredContent"],
        json!({"state":"Charge","event_ids":[6,5],"status":null})
    );
    assert!(!answer.to_string().contains("PRIVATE_"));
}

fn only(names: &[&str]) -> Named {
    Named::Only(names.iter().map(|name| (*name).to_owned()).collect())
}

fn text(answer: &Value) -> &str {
    answer["content"][0]["text"].as_str().unwrap()
}

fn tool_answer(tool: &str, access: &Access, success: bool, stdout: &str, stderr: &str) -> Value {
    let answer = super::tool_answer(tool, access, success, stdout, stderr);
    serde_json::from_str(&answer).expect("the answer is JSON")
}

fn ok(tool: &str, access: &Access, stdout: &Value) -> Value {
    tool_answer(tool, access, true, &format!("{stdout}\n"), "")
}

/// The text is the structured result, serialized: whatever one was denied,
/// the other was denied too.
fn assert_one_document(answer: &Value) {
    if let Some(structured) = answer.get("structuredContent") {
        assert_eq!(
            &serde_json::from_str::<Value>(text(answer)).unwrap(),
            structured
        );
    }
}

const READY: &str = r#"{"schema_version":1,"kind":"status_ready","ready":false,"sources":[
    {"name":"dev","kind":"aws","state":"ready","reason":"no MFA","expires_at":null,"next_actions":[],"role_arn":"arn:aws:iam::123456789012:role/Dev"},
    {"name":"gh","kind":"auth","state":"needs_human","reason":"no token is stored","expires_at":null,"next_actions":["kurama login gh"]},
    {"name":"pets","kind":"api","state":"ready","reason":"the API is called without a credential","expires_at":null,"next_actions":[]},
    {"name":"private","kind":"api","state":"needs_human","reason":"through auth gh: no token is stored","expires_at":null,"next_actions":["kurama login gh"]},
    {"name":"app","kind":"db","state":"ready","reason":"a local file","expires_at":null,"next_actions":[]}]}"#;

#[test]
fn ready_reports_the_sections_a_tool_could_reach_and_says_ready_of_those() {
    let document: Value = serde_json::from_str(READY).unwrap();
    let open = ok("ready", &Access::open(), &document);
    assert_eq!(
        open["structuredContent"]["sources"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(open["structuredContent"]["ready"], false);
    // A field the row gains later stays behind until it is permitted.
    assert!(!text(&open).contains("role_arn"), "{open}");
    assert_one_document(&open);

    let access = Access {
        apis: only(&["pets"]),
        databases: only(&["app"]),
        workspaces: only(&[]),
        ..Access::open()
    };
    let scoped = ok("ready", &access, &document);
    let names: Vec<&str> = scoped["structuredContent"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["pets", "app"]);
    // What is left is ready, whatever the rows left out were.
    assert_eq!(scoped["structuredContent"]["ready"], true);
    for hidden in ["dev", "gh", "private", "kurama login"] {
        assert!(!text(&scoped).contains(hidden), "{hidden}: {scoped}");
    }
    assert_one_document(&scoped);
}

/// No source left, whether the machine has none or the lists keep them all
/// back, is not ready; what to do first is passed on.
#[test]
fn ready_is_false_with_a_hint_and_not_because_no_row_is_left() {
    let document = json!({"schema_version": 1, "kind": "status_ready", "ready": false,
        "hint": "run `aws configure`", "sources": []});
    let open = ok("ready", &Access::open(), &document);
    assert_eq!(open["structuredContent"], document);

    let access = Access {
        apis: only(&[]),
        databases: only(&[]),
        ..Access::open()
    };
    let scoped = ok("ready", &access, &serde_json::from_str(READY).unwrap());
    assert_eq!(scoped["structuredContent"]["sources"], json!([]));
    assert_eq!(scoped["structuredContent"]["ready"], true);
}

#[test]
fn list_apis_lists_the_apis_a_tool_could_reach_with_the_fields_it_is_permitted() {
    let rows = json!([
        {"name": "pets", "kind": "api", "base_url": "https://pets.example/v1", "description": null,
         "auth": null, "auth_status": null, "aws_profile": null},
        {"name": "private", "kind": "api", "base_url": "https://internal.example", "description": "internal",
         "auth": "corp-sso", "auth_status": {"token": "valid", "needs_human": false}, "aws_profile": null,
         "spec_path": "/Users/me/specs/internal.json"},
    ]);
    let open = ok("list_apis", &Access::open(), &rows);
    let listed: Value = serde_json::from_str(text(&open)).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2);
    // The source a person logs in to stays; a field the row gains later
    // does not, until it is permitted.
    assert_eq!(listed[1]["auth"], "corp-sso");
    assert_eq!(listed[1]["auth_status"]["token"], "valid");
    assert!(!text(&open).contains("/Users/me"), "{open}");
    // An array has no structured form; the text is still the permitted one.
    assert!(open.get("structuredContent").is_none());

    let access = Access {
        apis: only(&["pets"]),
        ..Access::open()
    };
    let scoped = ok("list_apis", &access, &rows);
    assert!(text(&scoped).contains("pets.example"));
    for hidden in ["internal", "corp-sso"] {
        assert!(!text(&scoped).contains(hidden), "{hidden}: {scoped}");
    }
}

#[test]
fn a_query_answers_its_rows_without_the_file_host_or_profile_they_came_through() {
    let db = json!({
        "schema_version": 1, "kind": "db", "operation": "query", "target": "app",
        "meta": {
            "limits": {"max_rows": 1000}, "engine": {"name": "postgresql"},
            "host": "db.internal.example", "database": "/Users/me/app.sqlite3",
            "tunnel": {"kind": "ssm", "instance_id": "i-0123456789abcdef0", "region": "ap-northeast-1"},
            "transaction": {"read_only": true}, "consistency": "single_statement",
            "returned_rows": 1, "next_actions": []
        },
        "columns": [{"name": "n"}], "rows": [["1"]], "row_count": 1,
        "truncated": false, "stop_reason": null, "result_bytes": 3, "elapsed_ms": 5
    });
    let answer = ok("query_db", &Access::open(), &db);
    assert_eq!(answer["structuredContent"]["rows"], json!([["1"]]));
    assert_eq!(
        answer["structuredContent"]["meta"]["limits"]["max_rows"],
        1000
    );
    for dropped in ["db.internal.example", "/Users/me", "i-0123456789abcdef0"] {
        assert!(!text(&answer).contains(dropped), "{dropped}: {answer}");
    }
    assert_one_document(&answer);

    let data = json!({
        "schema_version": 1, "kind": "data", "operation": "describe", "target": "lake",
        "meta": {
            "limits": {}, "aws_profile": "prod-admin", "region": "ap-northeast-1",
            "sources": [{"name": "ids", "path": "/Users/me/data/ids.csv", "format": "csv", "skipped_lines": 1}],
            "inputs": [{"source": "ids", "uri": "s3://private-bucket/ids.csv", "size": 373, "etag": "abc", "modified": "2026-09-23T17:15:53Z"}],
            "input_count": 1
        },
        "columns": [], "rows": [], "row_count": 0, "engine": {"name": "duckdb"}
    });
    let answer = ok("query_data", &Access::open(), &data);
    let meta = &answer["structuredContent"]["meta"];
    assert_eq!(
        meta["sources"],
        json!([{"name": "ids", "format": "csv", "skipped_lines": 1}])
    );
    assert_eq!(
        meta["inputs"],
        json!([{"source": "ids", "size": 373, "modified": "2026-09-23T17:15:53Z"}])
    );
    for dropped in ["prod-admin", "/Users/me", "private-bucket"] {
        assert!(!text(&answer).contains(dropped), "{dropped}: {answer}");
    }
}

#[test]
fn call_api_answers_the_response_without_the_headers_that_carry_a_credential() {
    let envelope = json!({
        "status": 200,
        "headers": {
            "content-type": "application/json",
            "set-cookie": ["session=secret-session; HttpOnly", "csrf=secret-csrf"],
            "X-Api-Key": "secret-key",
            "link": "<https://pets.example/v1/pets?page=2>; rel=\"next\""
        },
        "body": {"pets": [{"id": 1}], "set-cookie": "a field of the body is the API's data"}
    });
    let answer = ok("call_api", &Access::open(), &envelope);
    let headers = answer["structuredContent"]["headers"].as_object().unwrap();
    assert_eq!(headers.keys().collect::<Vec<_>>(), ["content-type", "link"]);
    for dropped in ["secret-session", "secret-csrf", "secret-key"] {
        assert!(!text(&answer).contains(dropped), "{dropped}: {answer}");
    }
    assert_eq!(
        answer["structuredContent"]["body"]["set-cookie"],
        "a field of the body is the API's data"
    );
    assert_one_document(&answer);
}

#[test]
fn describe_operation_answers_the_contract_without_where_it_was_read_from() {
    let contract = json!({
        "schema_version": 1,
        "api": {"name": "store", "base_url": "https://pets.example/v1", "auth": "corp-sso"},
        "description": {"title": "Petstore", "version": "1", "source": {"kind": "stale", "url": "https://internal.example/openapi.json", "path": "/Users/me/specs/petstore.json", "fetched_at": "2026-09-26T00:00:00Z", "reason": "could not connect to internal.example"}},
        "options": [], "operations": [{"id": "pets/list"}], "warnings": []
    });
    let answer = ok("describe_operation", &Access::open(), &contract);
    assert_eq!(
        answer["structuredContent"]["operations"][0]["id"],
        "pets/list"
    );
    assert_eq!(
        answer["structuredContent"]["description"]["title"],
        "Petstore"
    );
    // How fresh the description is stays; where it is does not.
    assert_eq!(
        answer["structuredContent"]["description"]["source"],
        json!({"kind": "stale", "fetched_at": "2026-09-26T00:00:00Z"})
    );
    for dropped in ["/Users/me", "corp-sso", "internal.example"] {
        assert!(!text(&answer).contains(dropped), "{dropped}: {answer}");
    }
}

#[test]
fn the_operations_of_a_description_and_the_notes_of_the_vault_are_answered_whole() {
    let operations = json!([{"id": "pets/list", "method": "GET", "path": "/pets"}]);
    assert_eq!(
        text(&ok("list_operations", &Access::open(), &operations)),
        operations.to_string()
    );
    let note = json!({"path": "Wiki/a.md", "content": "text", "truncated": false});
    assert_eq!(
        ok("obsidian_read", &Access::open(), &note)["structuredContent"],
        note
    );
}

#[test]
fn a_failure_is_the_error_document_and_no_other_line_of_stderr() {
    let document = r#"{"schema_version":1,"error":{"code":"AUTH_LOGIN_REQUIRED","category":"human","exit_code":3,"message":"profile 'gh' has no usable token","hint":"run `kurama login gh`","retry":"after_human","next_actions":[{"message":"run `kurama login gh`"}],"internal_path":"/Users/me/.config/kurama/config.toml"}}"#;
    let stderr = format!(
        "# Loading profile: prod-admin\n2026-12-12T00:00:00Z DEBUG read /Users/me/.aws/config\n{document}\n"
    );
    let answer = tool_answer("call_api", &Access::open(), false, "", &stderr);
    assert_eq!(answer["isError"], true);
    let error = &answer["structuredContent"]["error"];
    assert_eq!(error["code"], "AUTH_LOGIN_REQUIRED");
    assert_eq!(error["next_actions"][0]["message"], "run `kurama login gh`");
    for dropped in ["prod-admin", "/Users/me", "DEBUG", "internal_path"] {
        assert!(!text(&answer).contains(dropped), "{dropped}: {answer}");
    }
    assert_one_document(&answer);
}

#[test]
fn a_failure_printed_as_an_error_line_becomes_the_same_document() {
    let stderr = "# reading the description\nerror[API_OPERATION_NOT_FOUND]: operation \"x\" is not in the API description\nhint: run `kurama api store --ops` to list the operations\n";
    let answer = tool_answer("describe_operation", &Access::open(), false, "", stderr);
    assert_eq!(
        answer["structuredContent"],
        json!({"error": {
            "code": "API_OPERATION_NOT_FOUND",
            "message": "operation \"x\" is not in the API description",
            "hint": "run `kurama api store --ops` to list the operations"
        }})
    );
    assert!(!text(&answer).contains("reading the description"));
    let no_hint = tool_answer("call_api", &Access::open(), false, "", "error[X]: plain\n");
    assert_eq!(no_hint["structuredContent"]["error"]["hint"], Value::Null);
    assert_eq!(no_hint["structuredContent"]["error"]["message"], "plain");
}

#[test]
fn a_failure_that_names_no_error_passes_nothing_of_stderr_on() {
    let stderr = "thread 'main' panicked at /Users/me/src/kurama/src/main.rs:1:1:\nboom\n";
    let answer = tool_answer("ready", &Access::open(), false, "", stderr);
    assert_eq!(answer["isError"], true);
    assert_eq!(
        answer["structuredContent"]["error"]["message"],
        "the command failed without an error line"
    );
    assert!(!text(&answer).contains("/Users/me"), "{answer}");
}

#[test]
fn a_query_cut_at_a_limit_answers_the_rows_it_had_with_the_error() {
    let partial = json!({
        "schema_version": 1, "kind": "db", "operation": "query", "target": "app",
        "meta": {"limits": {"max_rows": 2}, "database": "/Users/me/app.sqlite3", "returned_rows": 2},
        "columns": [{"name": "id"}], "rows": [["1"], ["2"]], "row_count": 2,
        "truncated": true, "stop_reason": "max_rows", "result_bytes": 6
    });
    let stderr = r#"{"schema_version":1,"error":{"code":"DB_FAILED","category":"tool","exit_code":1,"message":"result display limit reached","hint":null,"retry":"never","next_actions":[]}}"#;
    let answer = tool_answer(
        "query_db",
        &Access::open(),
        false,
        &partial.to_string(),
        stderr,
    );
    assert_eq!(answer["isError"], true);
    let document = &answer["structuredContent"];
    assert_eq!(document["rows"], json!([["1"], ["2"]]));
    assert_eq!(document["truncated"], true);
    assert_eq!(document["error"]["code"], "DB_FAILED");
    assert!(!text(&answer).contains("/Users/me"), "{answer}");
    assert_one_document(&answer);
}

#[test]
fn an_answer_that_is_not_rows_is_refused_whole_over_the_byte_limit() {
    let access = Access {
        max_result_bytes: Some(64),
        ..Access::open()
    };
    let body = "x".repeat(200);
    let envelope = json!({"status": 200, "headers": {}, "body": body});
    let refused = ok("call_api", &access, &envelope);
    assert_eq!(refused["isError"], true);
    assert!(
        text(&refused).contains("over [mcp] max_result_bytes (64)"),
        "{refused}"
    );
    assert!(!text(&refused).contains("xxxx"), "{refused}");
    // An HTTP error still prints the envelope: it is held to the limit too.
    let failed = tool_answer(
        "call_api",
        &access,
        false,
        &envelope.to_string(),
        "error[API_HTTP_ERROR]: HTTP 500\n",
    );
    assert!(!text(&failed).contains("xxxx"), "{failed}");
    let small = ok(
        "call_api",
        &access,
        &json!({"status": 204, "headers": {}, "body": null}),
    );
    assert_eq!(small["isError"], false);
}

fn rows_of(count: usize) -> Value {
    let rows: Vec<Value> = (0..count).map(|n| json!([n.to_string(), "x"])).collect();
    json!({
        "schema_version": 1, "kind": "db", "operation": "query", "target": "app",
        "meta": {"limits": {"max_rows": 1000}, "returned_rows": count},
        "columns": [{"name": "n"}, {"name": "x"}], "rows": rows, "row_count": count,
        "truncated": false, "stop_reason": null
    })
}

#[test]
fn a_query_that_ran_under_looser_limits_is_cut_to_the_operators_and_says_so() {
    // The request named no limit, so the command ran under its section's
    // 1000 rows: what leaves is still the operator's 3.
    let access = Access {
        max_rows: Some(3),
        ..Access::open()
    };
    for tool in ["query_db", "query_data"] {
        let cut = ok(tool, &access, &rows_of(10));
        let document = &cut["structuredContent"];
        assert_eq!(cut["isError"], true, "{tool}");
        assert_eq!(document["rows"].as_array().unwrap().len(), 3);
        assert_eq!(document["row_count"], 3);
        assert_eq!(document["truncated"], true);
        assert_eq!(document["stop_reason"], "max_rows");
        assert_eq!(document["meta"]["returned_rows"], 3);
        assert!(
            document["error"]["message"]
                .as_str()
                .unwrap()
                .contains("cut at [mcp] max_rows (3)"),
            "{cut}"
        );
        assert_one_document(&cut);
    }
    // At the limit or under it the answer is whole and says nothing.
    let whole = ok("query_db", &access, &rows_of(3));
    assert_eq!(whole["isError"], false);
    assert_eq!(whole["structuredContent"]["truncated"], false);
    assert!(whole["structuredContent"].get("error").is_none());
    assert_eq!(
        ok("query_db", &Access::open(), &rows_of(10))["isError"],
        false
    );
}

#[test]
fn the_byte_limit_counts_a_querys_rows_and_keeps_the_ones_that_fit() {
    // Each row is `["0","x"]`: 9 bytes.
    let access = Access {
        max_result_bytes: Some(30),
        ..Access::open()
    };
    let cut = ok("query_db", &access, &rows_of(10));
    let document = &cut["structuredContent"];
    assert_eq!(document["rows"].as_array().unwrap().len(), 3);
    assert_eq!(document["stop_reason"], "max_result_bytes");
    assert_eq!(cut["isError"], true);
    // The envelope around the rows is not what the limit counts: an answer
    // whose rows fit is whole, however long its `meta` is.
    assert_eq!(ok("query_db", &access, &rows_of(3))["isError"], false);
    // The command's own count stands when it kept to the limit.
    let mut counted = rows_of(4);
    counted["result_bytes"] = 20.into();
    assert_eq!(ok("query_db", &access, &counted)["isError"], false);
    counted["result_bytes"] = 31.into();
    assert_eq!(ok("query_db", &access, &counted)["isError"], true);
    // Both limits: the rows are cut to the smaller answer.
    let both = Access {
        max_rows: Some(5),
        max_result_bytes: Some(20),
        ..Access::open()
    };
    let cut = ok("query_db", &both, &rows_of(10));
    assert_eq!(
        cut["structuredContent"]["rows"].as_array().unwrap().len(),
        2
    );
    assert_eq!(cut["structuredContent"]["stop_reason"], "max_result_bytes");
}

#[test]
fn a_cut_the_command_made_itself_keeps_the_commands_error() {
    let access = Access {
        max_rows: Some(2),
        ..Access::open()
    };
    let mut partial = rows_of(2);
    partial["truncated"] = true.into();
    partial["stop_reason"] = "max_rows".into();
    let stderr = r#"{"schema_version":1,"error":{"code":"DB_FAILED","message":"result display limit reached"}}"#;
    let answer = tool_answer("query_db", &access, false, &partial.to_string(), stderr);
    assert_eq!(answer["structuredContent"]["error"]["code"], "DB_FAILED");
    assert_eq!(
        answer["structuredContent"]["rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // An error document has no rows to cut.
    let failed = tool_answer("query_db", &access, false, "", stderr);
    assert_eq!(failed["structuredContent"]["error"]["code"], "DB_FAILED");
}

#[test]
fn a_catalog_is_never_cut_and_a_preview_cut_at_its_limit_is_a_full_window() {
    let access = Access {
        max_rows: Some(2),
        max_result_bytes: Some(20),
        ..Access::open()
    };
    // Tables, schemas and the columns of a table are not what `max_rows`
    // counts: the command pages them or returns them whole, and a cut one
    // would keep a cursor that skips what was cut.
    for operation in ["tables", "schemas", "describe", "summary", "explain"] {
        let mut catalog = rows_of(10);
        catalog["operation"] = operation.into();
        catalog["meta"]["next_cursor"] = "after-row-10".into();
        let answer = ok("query_db", &access, &catalog);
        assert_eq!(answer["isError"], false, "{operation}");
        let document = &answer["structuredContent"];
        assert_eq!(document["rows"].as_array().unwrap().len(), 10);
        assert_eq!(document["truncated"], false);
        assert_eq!(document["meta"]["next_cursor"], "after-row-10");
    }
    let mut preview = rows_of(10);
    preview["operation"] = "preview".into();
    preview["result_bytes"] = 90.into();
    preview["meta"]["returned_result_bytes"] = 90.into();
    let answer = ok("query_data", &access, &preview);
    let document = &answer["structuredContent"];
    assert_eq!(answer["isError"], false);
    assert!(document.get("error").is_none());
    assert_eq!(document["rows"].as_array().unwrap().len(), 2);
    assert_eq!(document["truncated"], true);
    assert_eq!(document["stop_reason"], "max_rows");
    // The counts are of the rows that are left: two rows of 9 bytes.
    assert_eq!(document["result_bytes"], 18);
    assert_eq!(document["meta"]["returned_rows"], 2);
    assert_eq!(document["meta"]["returned_result_bytes"], 18);
    // Cut by the byte limit instead, a preview is partial like a query: the
    // command calls only a stop at `max_rows` a full window.
    let bytes_only = Access {
        max_result_bytes: Some(30),
        ..Access::open()
    };
    let answer = ok("query_data", &bytes_only, &preview);
    let document = &answer["structuredContent"];
    assert_eq!(answer["isError"], true);
    assert_eq!(document["stop_reason"], "max_result_bytes");
    assert!(
        document["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cut at [mcp] max_result_bytes (30)")
    );
    // Three rows of 9 bytes fit in 30; the fourth, which did not, is not
    // counted among the bytes that are left.
    assert_eq!(document["rows"].as_array().unwrap().len(), 3);
    assert_eq!(document["result_bytes"], 27);
    assert_eq!(document["meta"]["returned_rows"], 3);
    assert_eq!(document["meta"]["returned_result_bytes"], 27);
}

#[test]
fn an_answer_that_is_not_json_or_not_the_shape_its_rule_knows_is_not_passed_on() {
    let plain = tool_answer("ready", &Access::open(), true, "name  kind\ndev  aws\n", "");
    assert_eq!(plain["isError"], true);
    assert!(!text(&plain).contains("dev"), "{plain}");
    // `sources` is not the array the rule knows: none of it is permitted.
    let odd = ok(
        "ready",
        &Access::open(),
        &json!({"kind": "status_ready", "sources": "dev at /Users/me"}),
    );
    assert_eq!(odd["structuredContent"]["sources"], Value::Null);
}

#[test]
fn a_call_that_ran_nothing_is_a_tool_error_with_the_text_given() {
    let refused = failure("no tool exec");
    assert_eq!(refused["isError"], true);
    assert_eq!(text(&refused), "no tool exec");
    assert!(refused.get("structuredContent").is_none());
}

#[test]
fn every_tool_has_a_rule_or_is_named_as_answered_whole() {
    use crate::domain::functions::mcp::TOOL_NAMES;
    let whole: Vec<&str> = TOOL_NAMES
        .into_iter()
        .filter(|tool| matches!(permitted(tool), Whole))
        .collect();
    assert_eq!(
        whole,
        [
            "list_operations",
            "obsidian_search",
            "obsidian_read",
            "obsidian_files"
        ]
    );
}

/// As of a row, also in a failure, and none of a header goes with it.
#[test]
fn a_body_reaches_the_client_as_the_server_wrote_it() {
    let body = r#"{"id":1234567890123456789012345,"price":1.10,"most":1e999,"id":null}"#;
    let printed = |headers| format!(r#"{{"status":200,"headers":{headers},"body":{body}}}"#);
    let stdout = printed(r#"{"set-cookie":["a=1"],"etag":"x"}"#);
    let whole = super::tool_answer("call_api", &Access::open(), true, &stdout, "");
    let structured = format!(
        r#""structuredContent":{},"isError":false"#,
        printed(r#"{"etag":"x"}"#)
    );
    assert!(whole.contains(&structured), "{whole}");
    let failed = super::tool_answer("call_api", &Access::open(), false, &stdout, "error[X]: y\n");
    assert!(
        failed.contains(&format!(r#""body":{body},"error":{{"code":"X""#)),
        "{failed}"
    );
}

/// A `Value` between the command and the client would round these.
#[test]
fn a_number_of_a_row_reaches_the_client_with_every_digit() {
    let rows = r#"[[12345678901234567890123456789012345678,42.00,1e16,"NaN"],[1,2,3,"4"]]"#;
    let printed = format!(r#"{{"operation":"query","rows":{rows},"row_count":2}}"#);
    let answer = |access| super::tool_answer("query_db", &access, true, &printed, "");
    let whole = answer(Access::open());
    let text: Value = serde_json::from_str(&whole).unwrap();
    assert_eq!(text["content"][0]["text"], printed);
    let structured = format!(r#""structuredContent":{printed},"isError":false"#);
    assert!(whole.contains(&structured), "{whole}");

    // 57 bytes are what the first row has, not what a rounded one would.
    for (limit, kept) in [(57, 1), (56, 0)] {
        let cut = answer(Access {
            max_result_bytes: Some(limit),
            ..Access::open()
        });
        let cut: Value = serde_json::from_str(&cut).unwrap();
        assert_eq!(cut["structuredContent"]["row_count"], kept, "{limit}");
    }
}
