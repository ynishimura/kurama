//! Command-line interface: argument definition, parsing, bootstrap and
//! dispatch, plus the effect-based command handlers.
//!
//! ```text
//! main -> build_command (args) -> run:
//!   parser::parse_cli_command -> CliCommand
//!   bootstrap::bootstrap        -> Config (skipped for init)
//!   dispatch::execute_command   -> commands::* -> effects -> executor
//! ```
//!
//! Errors propagate as `anyhow::Error` with the typed cause kept in the
//! chain; `main` turns them into `error[CODE]` lines through `ErrorCode`.

pub mod args;
pub mod arguments;
pub mod bootstrap;
pub mod client;
pub(crate) mod client_error;
pub mod command;
pub mod commands;
mod completion;
pub mod dispatch;
pub mod effects;
pub mod error_code;
pub mod executor;
mod log_subscriber;
pub mod parser;

pub use args::build_command;
pub use client::{ClientInvocation, ClientKind, JsonErrorKind, asks_json, classify_invocation};
pub use client_error::add_usage_tip;
pub use completion::build_completed_command;
pub use error_code::ErrorCode;

use crate::adapters::config::Config;

/// `--jq` of the subcommand that runs.
fn find_jq_filter(matches: &clap::ArgMatches) -> Option<String> {
    let mut matches = matches;
    while let Some((_, inner)) = matches.subcommand() {
        matches = inner;
    }
    matches.try_get_one::<String>("jq").ok().flatten().cloned()
}

/// Parse, bootstrap when the command needs it, execute.
pub async fn run(matches: &clap::ArgMatches) -> anyhow::Result<()> {
    if let Some(filter) = find_jq_filter(matches) {
        crate::stdout::set_filter(filter);
    }
    let command = parser::parse_cli_command(matches);

    // `init` runs at every shell startup, `agent` is what an agent reads to
    // write the configuration, and `unset` clears a shell beside a broken one:
    // no config or logging for any.
    // A run under the JSON error contract keeps stderr to its error document
    // too, unless a person may have to read a login prompt there.
    let quiet = command.answers_with_json()
        || (command.leaves_stderr_to_json_errors()
            && !crate::shell::tui::terminal::stderr_is_a_terminal());
    let _quiet = quiet.then(crate::console::silence);
    let config = if command.needs_bootstrap() {
        bootstrap::bootstrap().await?
    } else {
        Config::default()
    };

    tracing::debug!("Parsed command: {:?}", command);
    if let Some(call) = command.contract().audited {
        crate::shell::audit::begin(call, &config, crate::shell::agent_policy::is_agent_run());
    }
    let result = dispatch::execute_command(command, config)
        .await
        .and_then(|()| Ok(crate::stdout::finish()?));
    let code = result.as_ref().err().map(ErrorCode::classify);
    crate::shell::audit::finish(
        Some(code.map_or(0, ErrorCode::exit_code)),
        code.map(ErrorCode::as_str),
    );
    result
}
