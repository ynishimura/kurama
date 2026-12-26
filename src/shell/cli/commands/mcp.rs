//! `kurama mcp`: an MCP server on stdio, or over Streamable HTTP with `--listen`, whose tools run kurama's own JSON commands as an agent.
//!
//! stdout carries the protocol only, one JSON-RPC message per line; over
//! HTTP it carries nothing and stderr gets one line per request. Each tool
//! call is this binary run again with `KURAMA_AGENT=1`, so the call goes
//! through the command line's own path: the `[agent]` policy, the audit
//! entry, the JSON envelope and the error document. The child gets no
//! terminal, so a call that needs a person ends with the error document and
//! its `next_actions` instead of waiting.

use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::{Arg, ArgAction, Command};
use tokio::sync::Semaphore;

use crate::adapters::config::Config;
use crate::adapters::config::audit::AuditConfig;
use crate::adapters::mcp_http::{Endpoint, HttpClient, bind, serve};
use crate::adapters::own_command::run_own_command;
use crate::adapters::secret_resolver::ConfiguredSecrets;
use crate::domain::functions::mcp::{Incoming, ToolRun, call_result, read_message};
use crate::domain::functions::mcp_access::Access;
use crate::domain::functions::mcp_answer::{failure, tool_answer};
use crate::domain::functions::mcp_http::McpToken;
use crate::domain::types::limits::MCP_HTTP;
use crate::ports::secret::SecretError;
use crate::ports::{AwsProfileCredentials, SecretResolver};
use crate::shell::agent_policy::AGENT_ENV;
use crate::shell::audit::{MCP_CALL_ENV, McpCall, record_mcp_refusal};
use crate::shell::aws_profile_credentials::AssumedRoles;

/// The address `[mcp] listen` names could not be listened on.
#[derive(Debug, thiserror::Error)]
#[error("cannot listen on {address}")]
pub struct McpListenFailed {
    pub address: SocketAddr,
    #[source]
    pub source: std::io::Error,
}

pub fn command() -> Command {
    Command::new("mcp")
        .about(
            "Serve MCP tools on stdio or over HTTP, every call as an agent's",
        )
        .long_about(
            "Serve kurama as an MCP server on stdio (JSON-RPC, one message per line).\n\n\
             Tools: ready, list_apis, list_operations, describe_operation, call_api,\n\
             query_data (in a build with analytics) and query_db, both read only, and\n\
             with [obsidian] obsidian_search, obsidian_read and obsidian_files. The local\n\
             diagnose_execution tool requires an explicit [mcp] tools entry and stdio.\n\
             Each call runs kurama's own JSON command with KURAMA_AGENT=1, so the [agent]\n\
             policy refuses what it refuses on the command line, the audit log records\n\
             the call, and a failure is the same JSON error document. Nothing prompts, and\n\
             nobody is asked with Touch ID: a call that needs a person returns that\n\
             document with its next_actions. stdout\n\
             carries the protocol only. The configuration is read at start: an invalid\n\
             one stops kurama mcp with CONFIG_INVALID.\n\n\
             [mcp] apis, databases and workspaces name the [api.*], [db.*] and [data.*]\n\
             sections the tools list and reach; max_rows and max_result_bytes cap an\n\
             answer. A tool's answer holds the fields that tool is permitted: local\n\
             paths, database hosts and credential headers stay on this machine.\n\n\
             With --listen, serve MCP Streamable HTTP (JSON responses, no session) on the\n\
             loopback address [mcp] listen names, for a client in the cloud reaching it\n\
             through a TLS proxy that sets a loopback Host. Every request carries the\n\
             token in Authorization, with or without `Bearer `. Use [mcp] token or\n\
             separate tokens and narrower lists under [mcp.clients.NAME].",
        )
        .arg(
            Arg::new("listen")
                .long("listen")
                .action(ArgAction::SetTrue)
                .help("Serve over HTTP with explicit tools, sections and a shared or per-client token"),
        )
}

pub async fn run(listen: bool, config: &Config) -> Result<()> {
    let calls = Calls {
        program: std::env::current_exe()?,
        deadline: Duration::from_secs(config.mcp.call_timeout),
        slots: Semaphore::new(config.mcp.max_concurrent_calls),
        audit: config.audit.clone(),
    };
    if listen {
        return run_http(config, calls).await;
    }
    let exposed = config.mcp.exposed_tools(config.obsidian.is_some());
    let access = config.mcp.access();
    // One request at a time: the next line is read only once this one is
    // answered, so a blocking read holds up nothing.
    for line in std::io::stdin().lock().split(b'\n') {
        let line = line?;
        if line.trim_ascii().is_empty() {
            continue;
        }
        let message = read_message(&line, &exposed, &access);
        let Some(answer) = calls.answer(None, &access, message).await else {
            continue;
        };
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "{answer}")?;
        stdout.flush()?;
    }
    Ok(())
}

async fn run_http(config: &Config, calls: Calls) -> Result<()> {
    let listen = config.mcp.listening()?;
    // Bound first: a port another process holds is not worth a 1Password
    // prompt.
    let (listener, address) = bind(listen.address)
        .await
        .map_err(|source| McpListenFailed {
            address: listen.address,
            source,
        })?;
    // Read once: a changed token takes a restart.
    let roles: Arc<dyn AwsProfileCredentials> =
        Arc::new(AssumedRoles::of_config(Arc::new(config.clone())));
    let secrets = ConfiguredSecrets::new(&config.onepassword, roles);
    let mut clients = Vec::<Arc<HttpClient>>::new();
    for scope in listen.clients {
        let token = McpToken::new(secrets.resolve(scope.token).await?)
            .ok_or_else(|| SecretError::invalid("[mcp] token holds an empty value"))?;
        if clients.iter().any(|client| client.token == token) {
            return Err(SecretError::invalid("[mcp] each client needs a distinct token").into());
        }
        clients.push(Arc::new(HttpClient {
            name: scope.name.map(str::to_owned),
            token,
            exposed: scope.tools.to_vec(),
            access: scope.access,
        }));
    }
    crate::console::write_line(&format!("listening on {address}"));
    let calls = Arc::new(calls);
    serve(
        listener,
        Arc::new(Endpoint {
            clients,
            answer_message: Arc::new(move |client, message| {
                let calls = Arc::clone(&calls);
                Box::pin(async move {
                    calls
                        .answer(client.name.as_deref(), &client.access, message)
                        .await
                })
            }),
            limits: MCP_HTTP,
        }),
    )
    .await;
    Ok(())
}

/// What a tools/call goes through, whichever transport brought it.
struct Calls {
    program: PathBuf,
    deadline: Duration,
    slots: Semaphore,
    audit: AuditConfig,
}

impl Calls {
    /// Do what `message` asks for; `None` for one that takes no answer.
    /// `client` is the configured name the token selected.
    async fn answer(
        &self,
        client: Option<&str>,
        access: &Access,
        message: Incoming,
    ) -> Option<String> {
        match message {
            Incoming::Nothing => None,
            Incoming::Answer(answer) => Some(answer.to_string()),
            Incoming::Refused { tool, answer } => {
                record_mcp_refusal(&self.audit, client, tool);
                Some(answer.to_string())
            }
            Incoming::Call { id, tool, run } => {
                let call = McpCall::allow(&self.audit, client, &tool);
                Some(call_result(&id, &self.run(call, &tool, &run, access).await))
            }
        }
    }

    /// Run one tool call as kurama's own command, and answer what the tool's
    /// output policy permits of it. Why the command could not be run is the
    /// system's text, which names this binary's path: the answer says only
    /// that it was not run, or that it did not end in time.
    async fn run(&self, call: McpCall, tool: &str, run: &ToolRun, access: &Access) -> String {
        let command = async {
            // The wait for a slot counts toward the call's deadline: a client
            // gives up after its own, whatever the server is doing.
            let _slot = self.slots.acquire().await;
            let env = [(AGENT_ENV, "1"), (MCP_CALL_ENV, call.id())];
            run_own_command(&self.program, &run.args, &env, run.stdin.as_deref()).await
        };
        let Ok(ended) = tokio::time::timeout(self.deadline, command).await else {
            return failure(&format!(
                "the call did not end within {} seconds",
                self.deadline.as_secs()
            ))
            .to_string();
        };
        match ended {
            Ok(output) => {
                call.answered();
                tool_answer(tool, access, output.success, &output.stdout, &output.stderr)
            }
            Err(_) => failure(&format!("{tool}: kurama could not run the command")).to_string(),
        }
    }
}
