//! File analysis CLI: read the request, run it cancellably, publish one bounded result.
use super::{
    data_command::{DataCommand, Explore},
    data_render::print_result,
};
use crate::{
    adapters::config::Config,
    domain::types::dataset::{DataError, DataOutput, InvalidInput},
    shell::{
        aws_profile_credentials::AssumeRoleCredentials,
        data_analysis::{FinishedAnalysis, PlannedAnalysis},
    },
};
use serde_json::Value;
use std::sync::Arc;
use tokio::signal::unix::{SignalKind, signal};

pub async fn run(command: DataCommand, config: Config) -> anyhow::Result<()> {
    #[cfg(not(feature = "bundled-duckdb"))]
    {
        let linked = crate::adapters::duckdb::connection::Connection::version();
        if linked != concat!("v", env!("KURAMA_HTTPFS_VERSION")) {
            return Err(DataError::Invalid(InvalidInput::DuckDbVersion(linked)).into());
        }
    }
    if command.explore != Explore::No {
        if crate::shell::tui::terminal::supports_tui() {
            // Boxed: the screen's own futures are nested as deep as rustc
            // computes a layout.
            let screen = crate::shell::tui::data::handle_data_explorer(command, config);
            return Box::pin(screen).await;
        }
        let refusal = match command.explore {
            Explore::Asked => InvalidInput::ExplorerNeedsTerminal,
            _ => InvalidInput::OperationRequired,
        };
        return Err(DataError::Invalid(refusal).into());
    }
    let (request, url_region) = command.read_request()?;
    if let Some(sql) = &request.args().sql {
        crate::shell::audit::note_sql(sql);
    }
    // One listener for the whole command, registered before anything starts:
    // a SIGINT reaches the listeners that exist when it arrives, and
    // `ctrl_c()` registers only when first polled, so one that arrived after
    // the worker had started and before the wait polled its listener was
    // lost, and the scan ran on until it was killed.
    let mut interrupt = signal(SignalKind::interrupt())
        .map_err(|_| DataError::Engine("installing the interrupt listener"))?;
    let roles = AssumeRoleCredentials::new(Arc::new(config.clone()));
    let workspace = command.workspace.as_deref();
    let planned = PlannedAnalysis::new(workspace, request, url_region, &config, &roles).await?;
    if command.dry_run {
        let mut output = planned.output();
        output.dry_run = Some(true);
        if let Some(filter) = &command.jq {
            println!("{}", project_output(&output, filter)?);
        } else {
            print_result(&output, command.json);
        }
        return Ok(());
    }
    // A person watching a long scan gets the elapsed seconds and nothing else:
    // how far along it is cannot be observed, so no number claims to know.
    // JSON mode is already silent; a pipe gets no carriage returns either.
    let ticking = !command.json && crate::shell::tui::terminal::rewrites_stderr_lines();
    let mut line = crate::console::ProgressLine::new();
    let finished = planned
        .run(
            &roles,
            async {
                interrupt.recv().await;
            },
            |scanning| {
                if ticking {
                    line.update(&format!("# scanning {}s", scanning.as_secs()));
                }
            },
        )
        .await;
    drop(line);
    let FinishedAnalysis {
        output,
        incomplete,
        export,
    } = finished?;
    let projection = command
        .jq
        .as_deref()
        .map(|filter| project_output(&output, filter))
        .transpose()?;
    if let Some((file, path)) = export {
        file.as_file().sync_all().map_err(DataError::Io)?;
        file.persist_noclobber(path)
            .map_err(|e| DataError::Io(e.error))?;
    }
    match projection {
        Some(value) => println!("{value}"),
        None => print_result(&output, command.json),
    }
    if incomplete {
        return Err(DataError::Incomplete.into());
    }
    Ok(())
}

fn project_output(output: &DataOutput, filter: &str) -> Result<Value, DataError> {
    crate::shell::cli::client::project_document(output, filter)
        .map_err(|_| DataError::Invalid(InvalidInput::InvalidProjection))
}
