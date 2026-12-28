//! TUI presentation layer
//!
//! This module provides the terminal user interface for KURAMA: the TEA
//! runtime in `tea/`, the shared terminal session and input event loop, plus
//! the design system every screen is built from: `theme` (colors, styles,
//! borders), `layout` (breakpoints and regions) and `components` (widgets).
//! `testing` holds the render helpers, fixtures and snapshot assertions used
//! by the view tests.

pub mod activity;
pub mod ask_box;
pub mod ask_runtime;
pub mod clicks;
pub mod components;
#[cfg(feature = "analytics")]
pub mod data;
pub mod database;
pub mod event;
pub mod explorer;
pub mod failure;
#[cfg(test)]
mod key_rules_tests;
pub mod layout;
pub mod request_thread;
pub mod s3;
pub mod session;
pub mod tea;
pub mod terminal;
pub mod terminal_query;
#[cfg(test)]
pub mod testing;
pub mod theme;

use crate::adapters::config::Config;
use anyhow::Result;

use crate::console::progress;
use crate::domain::functions::operation_command::shell_quote;
use crate::shell::way_out::until_interrupted;
use session::TuiSession;
use tea::requests::RoleRequest;
use tea::rows::login;
use tea::update::Handoff;

/// Run the TUI application. A row that hands off to other commands
/// (`login`, the API or database explorer) leaves the screen, runs each
/// command as `kurama <args>` would until one fails or Ctrl-C gives it up, and
/// opens the same screen again, with the error on it. The palette's operation
/// or history entry opens the explorer on that form.
pub async fn handle_tui_command(config: Config) -> Result<()> {
    // The CLI and the tests use the same TEA implementation. The Runtime is
    // created per selected profile so source-profile credentials stay
    // correct.
    let mut app = tea::TeaRuntime::with_config(config);
    loop {
        TuiSession::new(&app.config().tui)?.run(&mut app).await?;

        // stdout or KURAMA_ENV_SCRIPT must be written after leaving the
        // alternate screen so shell output is not hidden by terminal
        // restoration.
        app.flush_output()?;

        let Some(handoff) = app.take_handoff() else {
            return Ok(());
        };
        crate::console::allow_asking();
        let config = app.config().clone();
        match until_interrupted(run_handoff(handoff, config)).await {
            Some(Ok(then)) => app.resume(then),
            Some(Err(error)) => app.show_failure(&error),
            None => app.show_stopped(),
        }
    }
}

/// Returns the role to ask for once the screen is open again.
async fn run_handoff(handoff: Handoff, config: Config) -> Result<Option<RoleRequest>> {
    match handoff {
        Handoff::Run(commands) => {
            for args in commands {
                run_command(&args, config.clone()).await?;
            }
            Ok(None)
        }
        Handoff::SignIn { source, then } => {
            run_command(&login(&source), config).await?;
            Ok(Some(then))
        }
        Handoff::ConnectAws { portal, force } => {
            tea::sign_in(&portal, force).await?;
            Ok(None)
        }
        Handoff::Explore { api, entry } => {
            crate::shell::cli::commands::api::handle_explorer_at(&api, entry, config).await?;
            Ok(None)
        }
    }
}

/// `kurama <args>`, parsed and dispatched as the command line would be.
async fn run_command(args: &[String], config: Config) -> Result<()> {
    let words: Vec<_> = args.iter().map(|word| shell_quote(word)).collect();
    // What it opens may take a while to answer.
    progress!("# kurama {} (Ctrl-C to come back)", words.join(" "));
    let matches = crate::shell::cli::build_command()
        .try_get_matches_from(std::iter::once("kurama").chain(args.iter().map(String::as_str)))?;
    let command = crate::shell::cli::parser::parse_cli_command(&matches);
    Box::pin(crate::shell::cli::dispatch::execute_command(
        command, config,
    ))
    .await
}
