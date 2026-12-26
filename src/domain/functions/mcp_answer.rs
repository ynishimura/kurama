//! `kurama mcp`, pure: what of a tool's command answer reaches the client -- the fields each tool is permitted, one document for the text and the structured result, and a failure as the permitted fields of the error document.
//!
//! The command line keeps its JSON contract: `kurama status --json` or
//! `kurama db --json` print what they always did. This is what is cut from
//! that before it leaves the machine through MCP, where it lands in the
//! logs of whoever hosts the client: the names of sections no tool reaches,
//! local paths, database hosts, response headers that carry a credential,
//! and every line of stderr that is not kurama's one error.

use serde::{Serialize, Serializer, ser::SerializeMap};
use serde_json::{Map, Value, json, value::RawValue};

use super::mcp_access::Access;
use super::parameter_value::Properties;
use crate::domain::types::http::is_secret_header;

/// The part of a JSON value a client is given.
enum Permitted {
    /// The value as it is: what the tool was called for.
    Whole,
    /// A diagnostic leaf cannot carry a nested response.
    Scalar,
    /// The named members of an object, each held to its own rule; every
    /// other member stays behind.
    Fields(&'static [(&'static str, Permitted)]),
    /// Every element of an array, held to one rule.
    Each(&'static Permitted),
    /// Response headers, but those whose name says they carry a credential.
    Headers,
}

use Permitted::{Each, Fields, Headers, Scalar, Whole};

/// `kurama status --ready --json`: the rows `Access::lists` keeps.
const READY: Permitted = Fields(&[
    ("schema_version", Whole),
    ("kind", Whole),
    ("ready", Whole),
    ("hint", Whole),
    (
        "sources",
        Each(&Fields(&[
            ("name", Whole),
            ("kind", Whole),
            ("state", Whole),
            ("reason", Whole),
            ("expires_at", Whole),
            ("next_actions", Whole),
        ])),
    ),
]);

/// `kurama status --only api --json`: where an API is, whether a call goes
/// through, and the source a person logs in to when it does not.
const APIS: Permitted = Each(&Fields(&[
    ("name", Whole),
    ("kind", Whole),
    ("base_url", Whole),
    ("description", Whole),
    ("auth", Whole),
    ("auth_status", Whole),
    ("aws_profile", Whole),
]));

/// `kurama api API OPERATION --schema`: the contract, without where the
/// description was read from.
const CONTRACT: Permitted = Fields(&[
    ("schema_version", Whole),
    ("api", Fields(&[("name", Whole), ("base_url", Whole)])),
    (
        "description",
        Fields(&[
            ("title", Whole),
            ("version", Whole),
            ("description", Whole),
            ("server", Whole),
            // How fresh the description is, without the path or URL.
            ("source", Fields(&[("kind", Whole), ("fetched_at", Whole)])),
        ]),
    ),
    ("options", Whole),
    ("operations", Whole),
    ("warnings", Whole),
]);

/// `kurama api --include`: the response, without the headers that hand a
/// session to whoever reads them.
const ENVELOPE: Permitted = Fields(&[("status", Whole), ("headers", Headers), ("body", Whole)]);

/// `kurama db --json` and `kurama data --json`: the rows and how they were
/// cut, without the file, host, tunnel or AWS profile they came through.
const QUERY: Permitted = Fields(&[
    ("schema_version", Whole),
    ("kind", Whole),
    ("operation", Whole),
    ("target", Whole),
    (
        "meta",
        Fields(&[
            ("limits", Whole),
            ("engine", Whole),
            ("transaction", Whole),
            ("consistency", Whole),
            ("observed_at", Whole),
            ("returned_rows", Whole),
            ("returned_result_bytes", Whole),
            ("next_cursor", Whole),
            ("next_actions", Whole),
            ("region", Whole),
            ("region_source", Whole),
            ("bytes_transferred", Whole),
            ("request_count", Whole),
            ("input_count", Whole),
            ("input_bytes", Whole),
            ("inputs_omitted", Whole),
            (
                "sources",
                Each(&Fields(&[
                    ("name", Whole),
                    ("format", Whole),
                    ("skipped_lines", Whole),
                    ("guessed_comment", Whole),
                    ("guessed_date_format", Whole),
                    ("guessed_timestamp_format", Whole),
                    ("mixed_columns", Whole),
                ])),
            ),
            (
                "inputs",
                Each(&Fields(&[
                    ("source", Whole),
                    ("size", Whole),
                    ("modified", Whole),
                ])),
            ),
        ]),
    ),
    ("columns", Whole),
    ("rows", Whole),
    ("row_count", Whole),
    ("truncated", Whole),
    ("stop_reason", Whole),
    ("result_bytes", Whole),
    ("parquet", Whole),
    ("engine", Whole),
    ("elapsed_ms", Whole),
]);

/// kurama's JSON error document. Its text is kurama's own, written to be
/// read by whoever ran the command.
const ERROR: Permitted = Fields(&[
    ("schema_version", Whole),
    (
        "error",
        Fields(&[
            ("code", Whole),
            ("category", Whole),
            ("exit_code", Whole),
            ("message", Whole),
            ("hint", Whole),
            ("retry", Whole),
            ("next_actions", Whole),
            ("server", Whole),
            ("elapsed_ms", Whole),
            ("columns", Whole),
            ("columns_omitted", Whole),
        ]),
    ),
]);

/// What a client is given of `tool`'s answer. The operations of a
/// description and the notes of the vault are what their tools were called
/// for, and the vault's are held to `allow_paths` by the command itself.
fn permitted(tool: &str) -> &'static Permitted {
    match tool {
        "ready" => &READY,
        "list_apis" => &APIS,
        "describe_operation" => &CONTRACT,
        "call_api" => &ENVELOPE,
        "diagnose_execution" => &Fields(&[
            ("request_id", Scalar),
            ("account", Scalar),
            ("region", Scalar),
            ("machine", Scalar),
            ("operations", Each(&Scalar)),
            ("status", Scalar),
            ("state", Scalar),
            ("event_ids", Each(&Scalar)),
            ("evidence", Scalar),
            ("truncated", Scalar),
            ("confidence", Scalar),
            ("next_check", Scalar),
        ]),
        "query_db" | "query_data" => &QUERY,
        _ => &Whole,
    }
}

/// The member of `tool`'s answer that is data of others. It is passed on as the
/// command printed it: a [`Value`] rounds a number of many digits.
fn data_member(tool: &str) -> Option<&'static str> {
    match tool {
        "query_db" | "query_data" => Some("rows"),
        "call_api" => Some("body"),
        _ => None,
    }
}

/// The document that `tool`'s command printed, and its data apart from it. The
/// document has a null in its place.
fn read_document(tool: &str, stdout: &str) -> Option<(Value, Option<Box<RawValue>>)> {
    let Some(member) = data_member(tool) else {
        let document: Value = serde_json::from_str(stdout).ok()?;
        return (document.is_object() || document.is_array()).then_some((document, None));
    };
    let Properties(members) = serde_json::from_str(stdout).ok()?;
    let (mut document, mut data) = (Map::new(), None);
    for (name, value) in members {
        if name == member {
            document.insert(name, Value::Null);
            data = Some(value);
        } else {
            document.insert(name, serde_json::from_str(value.get()).ok()?);
        }
    }
    Some((document.into(), data))
}

/// The JSON of `document`, with `data` in the place of its `member`.
fn with_data(document: &Value, member: &str, data: &impl Serialize) -> String {
    struct WithData<'a, T>(&'a Map<String, Value>, &'a str, &'a T);

    impl<T: Serialize> Serialize for WithData<'_, T> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut document = serializer.serialize_map(Some(self.0.len()))?;
            for (name, value) in self.0 {
                if name == self.1 {
                    document.serialize_entry(name, self.2)?;
                } else {
                    document.serialize_entry(name, value)?;
                }
            }
            document.end()
        }
    }

    match document.as_object() {
        Some(members) => serde_json::to_string(&WithData(members, member, data)),
        None => serde_json::to_string(document),
    }
    .expect("a document serializes")
}

/// The rows as the command printed them.
type Rows = Vec<Box<RawValue>>;

/// The rows of a `query` or a `preview` held to the operator's limits,
/// whatever limits the command ran under: a request that names none runs
/// under its section's, which may allow more. Rows past `max_rows`, or past
/// `max_result_bytes` of rows, are left out, the answer says it was cut and
/// by which limit, and the limit comes back as `(key, value)`.
///
/// The other operations answer a catalog -- tables, schemas, the columns of
/// a table -- that the command pages or returns whole and never counts
/// against `max_rows`: cutting one would lose rows no argument reaches.
fn hold_rows(
    document: &mut Value,
    rows: &mut Rows,
    access: &Access,
) -> Option<(&'static str, u64)> {
    if !matches!(document["operation"].as_str(), Some("query" | "preview")) {
        return None;
    }
    // The command's own count of its rows' bytes, when it kept to the limit.
    let counted = document.get("result_bytes").and_then(Value::as_u64);
    let mut cut = None;
    if let Some(limit) = access.max_rows
        && rows.len() as u64 > limit
    {
        rows.truncate(limit as usize);
        cut = Some(("max_rows", limit));
    }
    let mut bytes = 0;
    if let Some(limit) = access.max_result_bytes
        && (cut.is_some() || counted.is_none_or(|bytes| bytes > limit))
    {
        let fitting = rows
            .iter()
            .take_while(|row| {
                let row = row.get().len() as u64;
                let fits = bytes + row <= limit;
                if fits {
                    bytes += row;
                }
                fits
            })
            .count();
        if fitting < rows.len() {
            rows.truncate(fitting);
            cut = Some(("max_result_bytes", limit));
        }
    } else if cut.is_some() {
        bytes = rows.iter().map(|row| row.get().len() as u64).sum();
    }
    let (reason, _) = cut?;
    let kept = rows.len();
    document["row_count"] = kept.into();
    document["truncated"] = true.into();
    document["stop_reason"] = reason.into();
    // What the answer says of itself is said of the rows that are left.
    for (count, value) in [
        ("/result_bytes", bytes),
        ("/meta/returned_rows", kept as u64),
        ("/meta/returned_result_bytes", bytes),
    ] {
        if let Some(count) = document.pointer_mut(count) {
            *count = value.into();
        }
    }
    cut
}

fn permit(value: Value, rule: &Permitted) -> Value {
    match (rule, value) {
        (Scalar, Value::Array(_) | Value::Object(_)) => Value::Null,
        (Whole | Scalar, value) => value,
        (Fields(fields), Value::Object(members)) => Value::Object(
            members
                .into_iter()
                .filter_map(|(name, member)| {
                    let (_, rule) = fields.iter().find(|(field, _)| *field == name)?;
                    Some((name, permit(member, rule)))
                })
                .collect(),
        ),
        (Each(rule), Value::Array(elements)) => Value::Array(
            elements
                .into_iter()
                .map(|element| permit(element, rule))
                .collect(),
        ),
        (Headers, Value::Object(headers)) => Value::Object(
            headers
                .into_iter()
                .filter(|(name, _)| !is_secret_header(name))
                .collect(),
        ),
        // Not the shape the rule knows: nothing of it is permitted.
        (Fields(_) | Each(_) | Headers, _) => Value::Null,
    }
}

/// A listing without the rows of what `access` keeps from the tools, and
/// `ready` said of the rows that are left. Where nothing is configured (the
/// document has a `hint`) it stays false.
fn list_within(tool: &str, access: &Access, mut document: Value) -> Value {
    let rows = match tool {
        "list_apis" => document.as_array_mut(),
        "ready" => document.get_mut("sources").and_then(Value::as_array_mut),
        _ => None,
    };
    let Some(rows) = rows else {
        return document;
    };
    rows.retain(|row| {
        let text = |key: &str| row.get(key).and_then(Value::as_str);
        matches!((text("kind"), text("name")), (Some(kind), Some(name)) if access.lists(kind, name))
    });
    if tool == "ready" {
        let ready = rows.iter().all(|row| row["state"] == "ready");
        document["ready"] = (ready && document.get("hint").is_none()).into();
    }
    document
}

/// The failure a command reported: its JSON error document (the last stderr
/// line that is one), or its `error[CODE]: message` line with the `hint:`
/// under it, as the same document. Nothing else of stderr is passed on: a
/// progress line, a log line or a panic names paths and sections.
fn reported_error(stderr: &str) -> Value {
    let document = stderr.lines().rev().find_map(|line| {
        serde_json::from_str::<Value>(line.trim())
            .ok()
            .filter(|document| document.get("error").is_some_and(Value::is_object))
    });
    if let Some(document) = document {
        return permit(document, &ERROR);
    }
    let mut lines = stderr
        .lines()
        .skip_while(|line| !line.starts_with("error["));
    let line = lines.next().and_then(|line| {
        let (code, message) = line.strip_prefix("error[")?.split_once("]: ")?;
        Some((code, message))
    });
    let Some((code, message)) = line else {
        return json!({ "error": { "message": "the command failed without an error line" } });
    };
    let hint = lines.next().and_then(|line| line.strip_prefix("hint: "));
    json!({ "error": { "code": code, "message": message, "hint": hint } })
}

fn answer(document: String, failed: bool) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        content: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        structured_content: Option<Box<RawValue>>,
        is_error: bool,
    }
    let answer = Answer {
        content: json!([{ "type": "text", "text": document }]),
        structured_content: document
            .starts_with('{')
            .then(|| RawValue::from_string(document).expect("the document is JSON")),
        is_error: failed,
    };
    serde_json::to_string(&answer).expect("an answer serializes")
}

/// The result of a tool whose command ran. A success is the permitted
/// fields of its stdout; a failure is its error, inside whatever the
/// command still printed (a query cut at a limit prints the rows it had).
/// The text and the structured result are one document, so neither can
/// carry what the other was denied. The answer is JSON text, in which a number
/// has every digit the command printed.
pub fn tool_answer(
    tool: &str,
    access: &Access,
    success: bool,
    stdout: &str,
    stderr: &str,
) -> String {
    let (printed, data) = read_document(tool, stdout).unzip();
    let printed =
        printed.map(|document| permit(list_within(tool, access, document), permitted(tool)));
    let mut document = match (success, printed) {
        (true, Some(document)) => document,
        (true, None) => {
            return failure(&format!("{tool}: the command answered no JSON document")).to_string();
        }
        (false, Some(Value::Object(mut partial))) => {
            partial.insert("error".into(), reported_error(stderr)["error"].take());
            Value::Object(partial)
        }
        (false, _) => reported_error(stderr),
    };
    let (member, data) = (data_member(tool), data.flatten());
    if member == Some("rows") {
        let rows = data.and_then(|rows| serde_json::from_str(rows.get()).ok());
        let mut rows: Rows = rows.unwrap_or_default();
        let cut = hold_rows(&mut document, &mut rows, access);
        // As the command itself has it: rows that were cut are partial and
        // a failure, but for a preview that stopped at `max_rows`, which is
        // a full window.
        let partial = cut.filter(|(limit, _)| {
            success && !(document["operation"] == "preview" && *limit == "max_rows")
        });
        if let Some((limit, value)) = partial {
            document["error"] = json!({
                "message": format!(
                    "the rows were cut at [mcp] {limit} ({value}); narrow the statement or select fewer columns"
                )
            });
        }
        let failed = !success || partial.is_some();
        return answer(with_data(&document, "rows", &rows), failed);
    }
    let document = match (member, data) {
        (Some(member), Some(data)) => with_data(&document, member, &data),
        _ => document.to_string(),
    };
    let size = document.len() as u64;
    match access.max_result_bytes {
        Some(limit) if size > limit => failure(&format!(
            "{tool}: the answer is {size} bytes, over [mcp] max_result_bytes ({limit}); ask for less of it"
        ))
        .to_string(),
        _ => answer(document, !success),
    }
}

/// A call refused before anything ran, a command that could not be run, or
/// one that did not end in time: `message` is written here, never taken
/// from the system's own error text.
pub fn failure(message: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
}

#[cfg(test)]
#[path = "mcp_answer_tests.rs"]
mod tests;
