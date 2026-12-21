//! `[mcp]`: what `kurama mcp` offers and, with `--listen`, where it listens and which clients it accepts.
//!
//! ```toml
//! [mcp]
//! listen = "127.0.0.1:8807"                         # --listen only; loopback only
//! token = "op://Agent/kurama-mcp-token/credential"  # --listen only; a reference, never the value
//! tools = ["list_operations", "describe_operation", "call_api"]  # required for --listen
//! apis = ["petstore"]                               # [api.*] the api tools see; required for --listen with one of them
//! databases = ["reporting"]                         # [db.*] query_db sees; required for --listen with it
//! workspaces = ["sales"]                            # [data.*] query_data sees; required for --listen with it
//! max_rows = 200                                    # rows of one query answer, at most
//! max_result_bytes = 262144                         # bytes of a query's rows, and of any other answer
//! call_timeout = 600                                # seconds, the wait for a slot included
//! max_concurrent_calls = 2                          # --listen only
//! ```

use std::collections::BTreeMap;
use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::adapters::error::CoreError;
use crate::domain::functions::mcp::{TOOL_NAMES, reads_obsidian};
use crate::domain::functions::mcp_access::{Access, Named};
use crate::domain::types::SecretRef;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct McpClient {
    token: SecretRef,
    tools: Vec<String>,
    #[serde(default)]
    apis: Vec<String>,
    #[serde(default)]
    databases: Vec<String>,
    #[serde(default)]
    workspaces: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpConfig {
    /// Named HTTP clients. Each can only narrow the listener's lists.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    clients: BTreeMap<String, McpClient>,
    /// The address `--listen` binds, which has to be a loopback one: the
    /// token travels in plain HTTP up to whatever terminates TLS.
    #[serde(default)]
    pub listen: Option<String>,
    /// Where the token clients send is read from.
    #[serde(default)]
    pub token: Option<SecretRef>,
    /// Tools to offer. Only stdio defaults to every available tool.
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    /// `[api.*]` profiles the api tools list and reach. Over stdio, every
    /// one when absent.
    #[serde(default)]
    pub apis: Option<Vec<String>>,
    /// `[db.*]` sections `query_db` reaches; once written, a SQLite file
    /// named by its path is refused.
    #[serde(default)]
    pub databases: Option<Vec<String>>,
    /// `[data.*]` workspaces `query_data` reaches; once written, an ad-hoc
    /// `args.from` is refused.
    #[serde(default)]
    pub workspaces: Option<Vec<String>>,
    /// Rows one `query_db` / `query_data` answer holds: a request may ask
    /// for fewer, never for more.
    #[serde(default)]
    pub max_rows: Option<u64>,
    /// Bytes of rows one query answer holds, and bytes of any other tool's
    /// answer.
    #[serde(default)]
    pub max_result_bytes: Option<u64>,
    /// Seconds one tool call may take, the wait for a slot included.
    #[serde(default = "default_call_timeout")]
    pub call_timeout: u64,
    /// Tool calls running at once over HTTP.
    #[serde(default = "default_max_concurrent_calls")]
    pub max_concurrent_calls: usize,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            clients: BTreeMap::new(),
            listen: None,
            token: None,
            tools: None,
            apis: None,
            databases: None,
            workspaces: None,
            max_rows: None,
            max_result_bytes: None,
            call_timeout: default_call_timeout(),
            max_concurrent_calls: default_max_concurrent_calls(),
        }
    }
}

fn default_call_timeout() -> u64 {
    600
}

fn default_max_concurrent_calls() -> usize {
    2
}

/// The HTTP scopes are checked before binding or reading any token.
pub struct McpListen<'a> {
    pub address: SocketAddr,
    pub clients: Vec<ClientScope<'a>>,
}

pub struct ClientScope<'a> {
    pub name: Option<&'a str>,
    pub token: &'a SecretRef,
    pub tools: &'a [String],
    pub access: Access,
}

/// The key that lists the sections `tool` names, when it names any.
fn resource_key(tool: &str) -> Option<&'static str> {
    match tool {
        "list_apis" | "list_operations" | "describe_operation" | "call_api" => Some("apis"),
        "query_db" => Some("databases"),
        "query_data" => Some("workspaces"),
        _ => None,
    }
}

impl McpConfig {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(listen) = &self.listen {
            listen_address(listen)?;
        }
        if self
            .token
            .as_ref()
            .is_some_and(|token| !token.is_reference())
        {
            return Err(format!(
                "token is the value itself; keep it in a secret store and name it ({})",
                SecretRef::schemes()
                    .map(|scheme| format!("{scheme}://"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(unknown) = self
            .tools
            .iter()
            .flatten()
            .find(|tool| !TOOL_NAMES.contains(&tool.as_str()))
        {
            return Err(format!(
                "tools names {unknown:?}, which is not one of {}",
                TOOL_NAMES.join(", ")
            ));
        }
        if self.token.is_some() && !self.clients.is_empty() {
            return Err("choose either token or named clients".into());
        }
        for (name, client) in &self.clients {
            if name.is_empty()
                || name.len() > 64
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
            {
                return Err(
                    "client names take 1 to 64 letters, digits, dots, hyphens or underscores"
                        .into(),
                );
            }
            if !client.token.is_reference() {
                return Err(format!(
                    "clients.{name}.token must name a secret store entry"
                ));
            }
            if client.tools.is_empty() {
                return Err(format!("clients.{name}.tools must list at least one tool"));
            }
            for (key, allowed, requested) in [
                ("tools", &self.tools, &client.tools),
                ("apis", &self.apis, &client.apis),
                ("databases", &self.databases, &client.databases),
                ("workspaces", &self.workspaces, &client.workspaces),
            ] {
                let allowed = allowed.as_deref().unwrap_or_default();
                if requested.iter().any(|name| !allowed.contains(name)) {
                    return Err(format!(
                        "clients.{name}.{key} must be a subset of [mcp] {key}"
                    ));
                }
            }
        }
        if self.max_rows == Some(0) {
            return Err("max_rows must be at least 1".to_owned());
        }
        // The smallest value a db or data request accepts.
        if self.max_result_bytes.is_some_and(|bytes| bytes < 2) {
            return Err("max_result_bytes must be at least 2".to_owned());
        }
        if self.call_timeout == 0 {
            return Err("call_timeout must be at least 1 second".to_owned());
        }
        if self.max_concurrent_calls == 0 {
            return Err("max_concurrent_calls must be at least 1".to_owned());
        }
        Ok(())
    }

    /// Diagnostics require an explicit opt-in. Vault tools default to the configured vault.
    pub fn exposed_tools(&self, obsidian: bool) -> Vec<String> {
        match &self.tools {
            Some(tools) => tools.clone(),
            None => TOOL_NAMES
                .into_iter()
                .filter(|tool| *tool != "diagnose_execution" && (obsidian || !reads_obsidian(tool)))
                .map(str::to_owned)
                .collect(),
        }
    }

    /// The sections a list names that the configuration does not hold, as
    /// `(key, name)`: a misspelt one would silently offer nothing.
    pub fn unknown_resources<'a>(
        &'a self,
        apis: &impl Fn(&str) -> bool,
        databases: &impl Fn(&str) -> bool,
        workspaces: &impl Fn(&str) -> bool,
    ) -> Vec<(&'static str, &'a str)> {
        let unknown = |key, list: &'a Option<Vec<String>>, known: &dyn Fn(&str) -> bool| {
            list.iter()
                .flatten()
                .filter(|name| !known(name))
                .map(|name| (key, name.as_str()))
                .collect::<Vec<_>>()
        };
        [
            unknown("apis", &self.apis, apis),
            unknown("databases", &self.databases, databases),
            unknown("workspaces", &self.workspaces, workspaces),
        ]
        .concat()
    }

    /// What the tools may name over stdio: every section of a kind no list
    /// was written for.
    pub fn access(&self) -> Access {
        let named = |list: &Option<Vec<String>>| match list {
            Some(names) => Named::Only(names.clone()),
            None => Named::Every,
        };
        Access {
            apis: named(&self.apis),
            databases: named(&self.databases),
            workspaces: named(&self.workspaces),
            max_rows: self.max_rows,
            max_result_bytes: self.max_result_bytes,
        }
    }

    /// A tool `tools` names that reads a vault no `[obsidian]` section names.
    pub fn obsidian_tool_without_a_vault(&self, obsidian: bool) -> Option<&str> {
        (!obsidian)
            .then(|| {
                self.tools
                    .iter()
                    .flatten()
                    .find(|tool| reads_obsidian(tool))
            })
            .flatten()
            .map(String::as_str)
    }

    /// The address and token `--listen` uses, or the key that is missing.
    pub fn listening(&self) -> Result<McpListen<'_>, CoreError> {
        let missing = |key: &str| CoreError::config(format!("[mcp] {key} is required by --listen"));
        let listen = self.listen.as_deref().ok_or_else(|| missing("listen"))?;
        if self.clients.is_empty() && self.token.is_none() {
            return Err(missing("token"));
        }
        let address =
            listen_address(listen).map_err(|error| CoreError::config(format!("[mcp] {error}")))?;
        let tools = self.tools.as_deref().unwrap_or_default();
        if tools.is_empty() {
            return Err(missing("tools"));
        }
        if tools.iter().any(|tool| tool == "diagnose_execution") {
            return Err(CoreError::config(
                "[mcp] diagnose_execution is available only on local stdio",
            ));
        }
        // Whoever holds the token is someone else's service: it reaches the
        // sections written down for it and no others, so a tool that names a
        // section needs its list.
        let lists = [
            ("apis", &self.apis),
            ("databases", &self.databases),
            ("workspaces", &self.workspaces),
        ];
        for tool in tools {
            let unlisted = lists
                .iter()
                .find(|(key, list)| resource_key(tool) == Some(*key) && list.is_none());
            if let Some((key, _)) = unlisted {
                return Err(CoreError::config(format!(
                    "[mcp] {key} is required by --listen: tools offers {tool}, which reaches the sections it names"
                )));
            }
        }
        // A kind no offered tool names is listed as empty: `ready` then
        // reports none of it.
        let access = |apis: &[String], databases: &[String], workspaces: &[String]| Access {
            apis: Named::Only(apis.to_vec()),
            databases: Named::Only(databases.to_vec()),
            workspaces: Named::Only(workspaces.to_vec()),
            max_rows: self.max_rows,
            max_result_bytes: self.max_result_bytes,
        };
        let clients = match &self.token {
            Some(token) => vec![ClientScope {
                name: None,
                token,
                tools,
                access: access(
                    self.apis.as_deref().unwrap_or_default(),
                    self.databases.as_deref().unwrap_or_default(),
                    self.workspaces.as_deref().unwrap_or_default(),
                ),
            }],
            None => self
                .clients
                .iter()
                .map(|(name, client)| ClientScope {
                    name: Some(name),
                    token: &client.token,
                    tools: &client.tools,
                    access: access(&client.apis, &client.databases, &client.workspaces),
                })
                .collect(),
        };
        Ok(McpListen { address, clients })
    }
}

fn listen_address(listen: &str) -> Result<SocketAddr, String> {
    let address: SocketAddr = listen.parse().map_err(|_| {
        format!("listen {listen:?} is not an address and port such as 127.0.0.1:8807")
    })?;
    if !address.ip().is_loopback() {
        return Err(format!(
            "listen {listen:?} is not a loopback address: the token would cross the network in plain HTTP; listen on 127.0.0.1 and let Tailscale Funnel or another front terminate TLS"
        ));
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::super::Config;

    fn error(content: &str) -> String {
        format!("{:#}", Config::parse(content).unwrap_err())
    }

    #[test]
    fn named_clients_can_only_narrow_the_listener() {
        let base = "[mcp]\nlisten = '127.0.0.1:0'\ntools = ['ready','call_api']\napis = ['pets']\n";
        let client = "[mcp.clients.reader]\ntoken = 'op://Agent/Reader/key'\ntools = ['ready']\n";
        let config = Config::parse(&format!("{SECTIONS}{base}{client}")).unwrap();
        assert!(config.mcp.listening().is_ok());
        for invalid in [
            format!("{base}token = 'op://Agent/Main/key'\n{client}"),
            format!("{base}{client}apis = ['other']"),
            format!("{base}{client}databases = ['app']"),
            format!("{base}{client}workspaces = ['lake']"),
            format!("{base}{}", client.replace("ready", "query_db")),
            format!(
                "{base}{}",
                client.replace("op://Agent/Reader/key", "PRIVATE_TOKEN")
            ),
            format!("{base}{}", client.replace("reader", "'bad name'")),
        ] {
            let reason = error(&format!("{SECTIONS}{invalid}"));
            assert!(reason.contains("mcp") && !reason.contains("PRIVATE_TOKEN"));
        }
    }

    #[test]
    fn without_a_section_every_tool_is_offered_and_nothing_listens() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.mcp.exposed_tools(false).len(), 7);
        assert_eq!(config.mcp.exposed_tools(true).len(), 10);
        assert_eq!(config.mcp.call_timeout, 600);
        assert_eq!(config.mcp.max_concurrent_calls, 2);
        let missing = config.mcp.listening().err().unwrap();
        assert!(
            missing
                .to_string()
                .contains("[mcp] listen is required by --listen")
        );
    }

    #[test]
    fn http_requires_an_explicit_list_of_tools_before_listening() {
        for tools in ["", "tools = []"] {
            let config = Config::parse(&format!(
                "[mcp]\nlisten = '127.0.0.1:0'\ntoken = 'op://a/b/c'\n{tools}"
            ))
            .unwrap();
            let error = config.mcp.listening().err().unwrap();
            assert!(error.to_string().contains("[mcp] tools"), "{error}");
        }
    }

    #[test]
    fn a_complete_section_listens_on_loopback_with_a_reference() {
        let config = Config::parse(
            "[mcp]\nlisten = \"127.0.0.1:0\"\ntoken = \"op://Agent/mcp/credential\"\n\
             tools = [\"call_api\"]\napis = []\ncall_timeout = 25\n",
        )
        .unwrap();
        let listen = config.mcp.listening().unwrap();
        assert!(listen.address.ip().is_loopback());
        assert_eq!(config.mcp.exposed_tools(false), ["call_api"]);
        let ipv6 = Config::parse(
            "[mcp]\nlisten = \"[::1]:8807\"\ntoken = \"op://a/b/c\"\ntools = ['ready']\n",
        )
        .unwrap();
        assert!(ipv6.mcp.listening().is_ok());
        let no_token = Config::parse("[mcp]\nlisten = \"127.0.0.1:8807\"\n").unwrap();
        let missing = no_token.mcp.listening().err().unwrap();
        assert!(
            missing
                .to_string()
                .contains("[mcp] token is required by --listen")
        );
    }

    const SECTIONS: &str = "[api.pets]\nbase_url = 'https://pets.example'\n\
                            [db.app]\nengine = 'sqlite'\npath = '/tmp/app.sqlite3'\n\
                            [data.lake]\nroot_dir = '/tmp/lake'\n\
                            [[data.lake.sources]]\nname = 'ids'\npath = 'ids.csv'\n";

    #[test]
    fn over_stdio_a_kind_without_a_list_is_open_and_a_list_narrows_its_own_kind() {
        use crate::domain::functions::mcp_access::{Access, Named};
        assert_eq!(Config::parse("").unwrap().mcp.access(), Access::open());
        let config = Config::parse(&format!(
            "[mcp]\ndatabases = ['app']\nmax_rows = 200\nmax_result_bytes = 4096\n{SECTIONS}"
        ))
        .unwrap();
        assert_eq!(
            config.mcp.access(),
            Access {
                apis: Named::Every,
                databases: Named::Only(vec!["app".into()]),
                workspaces: Named::Every,
                max_rows: Some(200),
                max_result_bytes: Some(4096),
            }
        );
    }

    #[rstest::rstest]
    #[case("list_apis", "apis")]
    #[case("list_operations", "apis")]
    #[case("describe_operation", "apis")]
    #[case("call_api", "apis")]
    #[case("query_db", "databases")]
    #[case("query_data", "workspaces")]
    fn http_requires_the_list_of_every_kind_an_offered_tool_names(
        #[case] tool: &str,
        #[case] key: &str,
    ) {
        let section = |lists: &str| {
            Config::parse(&format!(
                "[mcp]\nlisten = '127.0.0.1:0'\ntoken = 'op://a/b/c'\ntools = ['{tool}']\n{lists}{SECTIONS}"
            ))
            .unwrap()
        };
        let others: String = ["apis", "databases", "workspaces"]
            .into_iter()
            .filter(|other| *other != key)
            .map(|other| format!("{other} = []\n"))
            .collect();
        let error = section(&others).mcp.listening().err().unwrap().to_string();
        assert!(
            error.contains(&format!(
                "[mcp] {key} is required by --listen: tools offers {tool}"
            )),
            "{error}"
        );
        // An empty list is a list: the tool is offered and reaches nothing.
        assert!(section(&format!("{key} = []\n")).mcp.listening().is_ok());
    }

    #[test]
    fn over_http_a_kind_without_a_list_offers_nothing() {
        use crate::domain::functions::mcp_access::Named;
        let config = Config::parse(&format!(
            "[mcp]\nlisten = '127.0.0.1:0'\ntoken = 'op://a/b/c'\ntools = ['ready', 'call_api']\n\
             apis = ['pets']\nmax_rows = 10\n{SECTIONS}"
        ))
        .unwrap();
        let access = config.mcp.listening().unwrap().clients.remove(0).access;
        assert_eq!(access.apis, Named::Only(vec!["pets".into()]));
        // `ready` names no section, so it needs no list -- and lists none
        // of a kind nobody wrote down.
        assert_eq!(access.databases, Named::Only(vec![]));
        assert_eq!(access.workspaces, Named::Only(vec![]));
        assert_eq!(access.max_rows, Some(10));
        assert!(!access.lists("db", "app"));
        assert!(!access.lists("aws", "dev"));
    }

    #[rstest::rstest]
    #[case("apis = ['pets', 'petz']", "[mcp] apis names \"petz\"")]
    #[case("databases = ['ap']", "[mcp] databases names \"ap\"")]
    #[case("workspaces = ['lake', 'pond']", "[mcp] workspaces names \"pond\"")]
    fn a_list_that_names_no_section_is_a_configuration_error(
        #[case] line: &str,
        #[case] expected: &str,
    ) {
        let message = error(&format!("[mcp]\n{line}\n{SECTIONS}"));
        assert!(message.contains(expected), "{message}");
        assert!(
            message.contains("the configuration has no such section"),
            "{message}"
        );
    }

    #[rstest::rstest]
    #[case("listen = \"0.0.0.0:8807\"", "is not a loopback address")]
    #[case("listen = \"192.168.1.2:8807\"", "is not a loopback address")]
    #[case("listen = \"localhost:8807\"", "is not an address and port")]
    #[case("token = \"plain-token-value\"", "token is the value itself")]
    #[case("tools = [\"exec\"]", "tools names \"exec\"")]
    #[case(
        "tools = [\"obsidian_read\"]",
        "tools names \"obsidian_read\", which reads the vault an [obsidian] section names"
    )]
    #[case("max_rows = 0", "max_rows must be at least 1")]
    #[case("max_result_bytes = 1", "max_result_bytes must be at least 2")]
    #[case("call_timeout = 0", "call_timeout must be at least 1 second")]
    #[case("max_concurrent_calls = 0", "max_concurrent_calls must be at least 1")]
    fn a_value_kurama_cannot_use_is_a_configuration_error(
        #[case] line: &str,
        #[case] expected: &str,
    ) {
        let message = error(&format!("[mcp]\n{line}\n"));
        assert!(message.contains("[mcp] "), "{message}");
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains("plain-token-value"), "{message}");
    }
}
