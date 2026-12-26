//! `kurama mcp`, pure: which APIs, databases and workspaces `[mcp]` lets a client name, held alike where a tool lists them and where a tool reaches them, and the limits a query answers under.
//!
//! One `Access` answers both questions, so a tool that lists cannot show
//! what a tool that reaches would refuse. A resource is named by its section
//! in the configuration: once a list is written, a path or a URL in a
//! name's place is refused with everything else the list leaves out.

use serde_json::Value;

/// The resources of one kind a client may name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// No list was written: every configured one, and over stdio whatever
    /// the command line itself takes in its place.
    Every,
    /// The sections the list names, and nothing else.
    Only(Vec<String>),
}

impl Named {
    pub fn permits(&self, name: &str) -> bool {
        match self {
            Self::Every => true,
            Self::Only(names) => names.iter().any(|named| named == name),
        }
    }
}

/// What `[mcp]` lets the tools reach, and how much one answer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// `[api.*]` profiles `list_apis`, `list_operations`,
    /// `describe_operation` and `call_api` see.
    pub apis: Named,
    /// `[db.*]` sections `query_db` sees.
    pub databases: Named,
    /// `[data.*]` workspaces `query_data` sees.
    pub workspaces: Named,
    /// Rows one `query_db` / `query_data` answer holds, at most.
    pub max_rows: Option<u64>,
    /// Bytes of rows one query answer holds, and bytes of any other answer.
    pub max_result_bytes: Option<u64>,
}

/// What a `query_data` request may set once `[mcp] workspaces` is written:
/// what to read and how much of it. Another input, an AWS profile or an S3
/// connection, the reader's options and the engine's bounds are the
/// workspace's.
const WORKSPACE_ARGS: [&str; 7] = [
    "table",
    "columns",
    "sql",
    "explain",
    "max_rows",
    "max_result_bytes",
    "query_timeout_secs",
];

/// The `args` of a query tool's request that are set, by name. The request
/// is read here the way the checks read it, an object with named members:
/// the command would also take `args` as a list of positions, which names
/// nothing a check could find. `file` has the command read a local file as
/// the statement, so it is never offered: a client sends `sql`.
fn request_args<'a>(
    tool: &str,
    arguments: &'a Value,
) -> Result<Option<impl Iterator<Item = (&'a String, &'a Value)>>, String> {
    if !matches!(tool, "query_db" | "query_data") {
        return Ok(None);
    }
    let args = match arguments.pointer("/request/args") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(args)) => args,
        Some(_) => return Err(format!("{tool}: `request.args` is an object")),
    };
    if args.get("file").is_some_and(|file| !file.is_null()) {
        return Err(format!(
            "{tool}: `args.file` is not offered over MCP: send the statement as `args.sql`"
        ));
    }
    Ok(Some(args.iter().filter(|(_, value)| !value.is_null())))
}

impl Access {
    /// Every resource and no limit of its own: stdio without `[mcp]` lists,
    /// as the tests of every file that takes an `Access` write it.
    #[cfg(test)]
    pub fn open() -> Self {
        Self {
            apis: Named::Every,
            databases: Named::Every,
            workspaces: Named::Every,
            max_rows: None,
            max_result_bytes: None,
        }
    }

    /// Whether no list narrows anything: only then does `ready` report the
    /// AWS profiles and `[auth.*]` sources, which no tool can name.
    fn names_nothing(&self) -> bool {
        [&self.apis, &self.databases, &self.workspaces]
            .into_iter()
            .all(|named| *named == Named::Every)
    }

    /// Whether `tool` may reach the resource `arguments` names. A refusal
    /// reads the same for a section that exists and one that does not, so
    /// it cannot be used to ask which sections there are.
    pub fn check(&self, tool: &str, arguments: &Value) -> Result<(), String> {
        let (key, named, argument) = match tool {
            "list_operations" | "describe_operation" | "call_api" => ("apis", &self.apis, "api"),
            "query_db" => ("databases", &self.databases, "database"),
            "query_data" => ("workspaces", &self.workspaces, "workspace"),
            _ => return Ok(()),
        };
        let args = request_args(tool, arguments)?;
        if *named == Named::Every {
            return Ok(());
        }
        // The workspace says where its data is and what reading it may
        // cost: a client says what to read of it and how much.
        let unlisted = args
            .into_iter()
            .flatten()
            .find(|(name, _)| tool == "query_data" && !WORKSPACE_ARGS.contains(&name.as_str()));
        if let Some((name, _)) = unlisted {
            return Err(format!(
                "{tool}: `args.{name}` is not offered: [mcp] {key} names the workspaces a client reads, and each reads its own inputs under its own settings"
            ));
        }
        match arguments.get(argument).and_then(Value::as_str) {
            Some(name) if named.permits(name) => Ok(()),
            Some(name) => Err(format!(
                "{tool}: {argument} {name:?} is not one [mcp] {key} names"
            )),
            // The other tools require their argument and say so themselves.
            None if tool == "query_data" => Err(format!(
                "{tool}: `{argument}` is required: [mcp] {key} names the workspaces a client reads"
            )),
            None => Ok(()),
        }
    }

    /// The request a query tool runs: the client's, with a row or byte limit
    /// that a `query` or a `preview` asked for lowered to the operator's. A
    /// request that names none runs under its section's, which may be
    /// stricter; `mcp_answer` holds what comes back to the operator's
    /// either way. The other operations answer a catalog, which the limits
    /// do not count, and a limit that is not a number is left for the
    /// command to refuse.
    pub fn bound_request(&self, mut request: Value) -> Value {
        if !matches!(request["operation"].as_str(), Some("query" | "preview")) {
            return request;
        }
        let Some(args) = request.get_mut("args").and_then(Value::as_object_mut) else {
            return request;
        };
        for (name, limit) in [
            ("max_rows", self.max_rows),
            ("max_result_bytes", self.max_result_bytes),
        ] {
            if let (Some(limit), Some(asked)) = (limit, args.get(name).and_then(Value::as_u64)) {
                args.insert(name.to_owned(), asked.min(limit).into());
            }
        }
        request
    }

    /// A row of `list_apis` or `ready`, by its `kind` and `name`: whether a
    /// tool could reach what it names.
    pub fn lists(&self, kind: &str, name: &str) -> bool {
        match kind {
            "api" => self.apis.permits(name),
            "db" => self.databases.permits(name),
            _ => self.names_nothing(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn only(names: &[&str]) -> Named {
        Named::Only(names.iter().map(|name| (*name).to_owned()).collect())
    }

    fn scoped() -> Access {
        Access {
            apis: only(&["pets"]),
            databases: only(&["app"]),
            workspaces: only(&["lake"]),
            ..Access::open()
        }
    }

    #[test]
    fn without_a_list_every_name_a_path_and_an_ad_hoc_input_pass() {
        let access = Access::open();
        for (tool, arguments) in [
            ("call_api", json!({"api": "anything", "target": "/x"})),
            ("query_db", json!({"database": "/tmp/any.sqlite3"})),
            (
                "query_data",
                json!({"request": {"operation": "preview", "args": {"from": ["/tmp/a.csv"]}}}),
            ),
            ("ready", json!({})),
        ] {
            assert_eq!(access.check(tool, &arguments), Ok(()), "{tool}");
        }
    }

    #[test]
    fn a_list_admits_its_names_and_refuses_the_rest_before_anything_runs() {
        let access = scoped();
        for tool in ["list_operations", "describe_operation", "call_api"] {
            assert_eq!(access.check(tool, &json!({"api": "pets"})), Ok(()));
            assert_eq!(
                access.check(tool, &json!({"api": "private"})),
                Err(format!(
                    "{tool}: api \"private\" is not one [mcp] apis names"
                ))
            );
        }
        assert_eq!(
            access.check("query_db", &json!({"database": "app"})),
            Ok(())
        );
        // A SQLite file named by its path is not a section the list names.
        for database in ["other", "/Users/me/Library/Messages/chat.db", "./app.db"] {
            assert!(
                access
                    .check("query_db", &json!({ "database": database }))
                    .is_err(),
                "{database}"
            );
        }
        assert_eq!(
            access.check("query_data", &json!({"workspace": "lake", "request": {}})),
            Ok(())
        );
        assert!(
            access
                .check("query_data", &json!({"workspace": "other", "request": {}}))
                .is_err()
        );
    }

    #[test]
    fn a_refusal_reads_the_same_whether_or_not_the_section_exists() {
        // `Access` never sees the configuration, so it cannot tell them apart.
        let access = scoped();
        let refused = |name: &str| {
            access
                .check("call_api", &json!({ "api": name }))
                .unwrap_err()
                .replace(name, "NAME")
        };
        assert_eq!(refused("private"), refused("no-such-api"));
    }

    #[test]
    fn listed_workspaces_take_what_to_read_and_how_much_and_nothing_else() {
        let access = scoped();
        let query = |args: Value| {
            access.check(
                "query_data",
                &json!({"workspace": "lake", "request": {"operation": "query", "args": args}}),
            )
        };
        assert_eq!(
            query(json!({"sql": "SELECT 1", "columns": ["a"], "max_rows": 5, "explain": true})),
            Ok(())
        );
        // Another input, another identity, the reader's options, the
        // engine's bounds: each is the workspace's own.
        for (name, value) in [
            ("from", json!(["s3://bucket/key.csv"])),
            ("aws_profile", json!("prod-admin")),
            ("s3_source", json!("archive")),
            ("region", json!("us-east-1")),
            ("memory_limit", json!("64GB")),
            ("threads", json!(64)),
            ("max_source_bytes", json!(1_u64 << 50)),
            ("max_source_objects", json!(1000000)),
            ("allow_spill", json!(true)),
            ("delimiter", json!(";")),
            ("export", json!("/tmp/out.csv")),
            ("a_key_a_later_version_adds", json!(1)),
        ] {
            let refused = query(json!({"sql": "SELECT 1", name: value})).unwrap_err();
            assert!(
                refused.contains(&format!("`args.{name}` is not offered")),
                "{refused}"
            );
        }
        // Null is how a client spells "not set".
        assert_eq!(query(json!({"sql": "SELECT 1", "region": null})), Ok(()));
        assert!(
            access
                .check("query_data", &json!({"request": {"operation": "tables"}}))
                .unwrap_err()
                .contains("`workspace` is required")
        );
        // The api and database tools say a missing argument themselves.
        assert_eq!(access.check("call_api", &json!({})), Ok(()));
    }

    #[test]
    fn a_request_names_its_arguments_and_never_a_file_whatever_the_lists_say() {
        for access in [Access::open(), scoped()] {
            for (tool, target) in [("query_db", "database"), ("query_data", "workspace")] {
                let call = |args: Value| {
                    let name = if tool == "query_db" { "app" } else { "lake" };
                    access.check(
                        tool,
                        &json!({target: name, "request": {"operation": "query", "args": args}}),
                    )
                };
                // Positions instead of names: the command would read them,
                // and no check could find a limit or an export among them.
                for positional in [json!([null, null, "SELECT 1"]), json!("sql"), json!(7)] {
                    assert_eq!(
                        call(positional),
                        Err(format!("{tool}: `request.args` is an object"))
                    );
                }
                let file = call(json!({"file": "/Users/me/.aws/credentials"})).unwrap_err();
                assert!(file.contains("`args.file` is not offered"), "{file}");
                assert_eq!(call(json!({"sql": "SELECT 1", "file": null})), Ok(()));
                assert_eq!(call(Value::Null), Ok(()));
            }
        }
    }

    #[test]
    fn each_kind_is_listed_on_its_own() {
        let access = Access {
            apis: only(&["pets"]),
            ..Access::open()
        };
        assert!(access.check("call_api", &json!({"api": "other"})).is_err());
        assert_eq!(
            access.check("query_db", &json!({"database": "/tmp/a.db"})),
            Ok(())
        );
    }

    #[test]
    fn a_limit_a_request_names_is_lowered_to_the_operators_and_none_is_added() {
        let access = Access {
            max_rows: Some(200),
            max_result_bytes: Some(4096),
            ..Access::open()
        };
        let bound = |request: Value| access.bound_request(request);
        assert_eq!(
            bound(
                json!({"operation": "query", "args": {"sql": "SELECT 1", "max_rows": 1000000, "max_result_bytes": 9}})
            ),
            json!({"operation": "query", "args": {"sql": "SELECT 1", "max_rows": 200, "max_result_bytes": 9}})
        );
        assert_eq!(
            bound(json!({"operation": "preview", "args": {"table": "t", "max_rows": 1000}}))["args"]
                ["max_rows"],
            200
        );
        // A catalog is not what the limits count: its request is the client's.
        let describe = json!({"operation": "describe", "args": {"table": "t", "max_rows": 1000}});
        assert_eq!(bound(describe.clone()), describe);
        // A request that names no limit runs under its section's, which may
        // be stricter than the operator's: writing ours in would raise it.
        for unnamed in [
            json!({"operation": "tables"}),
            json!({"operation": "query", "args": {"sql": "SELECT 1"}}),
            json!({"operation": "query", "args": {"sql": "SELECT 1", "max_rows": null}}),
        ] {
            assert_eq!(bound(unnamed.clone()), unnamed);
        }
        // Not a number: the command refuses it, with its own error document.
        assert_eq!(
            bound(json!({"operation": "query", "args": {"max_rows": "all"}}))["args"]["max_rows"],
            "all"
        );
        let request = json!({"operation": "query", "args": {"sql": "SELECT 1", "max_rows": 5000}});
        assert_eq!(Access::open().bound_request(request.clone()), request);
    }

    #[test]
    fn a_listing_shows_what_a_tool_could_reach_and_no_more() {
        let open = Access::open();
        for (kind, name) in [
            ("aws", "dev"),
            ("auth", "gh"),
            ("api", "pets"),
            ("db", "app"),
        ] {
            assert!(open.lists(kind, name), "{kind}");
        }
        let access = scoped();
        assert!(access.lists("api", "pets"));
        assert!(!access.lists("api", "private"));
        assert!(access.lists("db", "app"));
        assert!(!access.lists("db", "other"));
        // No tool names an AWS profile or an auth source.
        assert!(!access.lists("aws", "dev"));
        assert!(!access.lists("auth", "gh"));
        let apis_only = Access {
            apis: only(&["pets"]),
            ..Access::open()
        };
        assert!(apis_only.lists("db", "anything"));
        assert!(!apis_only.lists("aws", "dev"));
    }
}
