//! File analysis CLI: read the request, run it cancellably, publish one bounded result.
use super::{
    data_command::{DataCommand, Explore},
    data_render::print_text_result,
};
use crate::stdout::json_lines;
use crate::stdout::print_json;
use crate::stdout::print_lines;
use crate::{
    adapters::config::Config,
    domain::types::dataset::{DataError, InvalidInput},
    shell::{
        aws_profile_credentials::AssumeRoleCredentials,
        data_analysis::{FinishedAnalysis, PlannedAnalysis},
        way_out::{catch_interrupts, stop_catching_interrupts},
    },
};
use std::sync::Arc;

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
    let roles = AssumeRoleCredentials::new(Arc::new(config.clone()));
    let workspace = command.workspace.as_deref();
    let planned = PlannedAnalysis::new(workspace, request, url_region, &config, &roles).await?;
    if command.dry_run {
        let mut output = planned.output();
        output.dry_run = Some(true);
        match command.json {
            true => print_json(&output)?,
            false => print_text_result(&output),
        }
        return Ok(());
    }
    let credentials = planned.assume_role(&roles).await?;
    // Until here Ctrl-C ends the process, whatever it waits for. A scan is
    // stopped in the engine and reported.
    let interrupt = catch_interrupts();
    // A person watching a long scan gets the elapsed seconds and nothing else:
    // how far along it is cannot be observed, so no number claims to know.
    // JSON mode is already silent; a pipe gets no carriage returns either.
    let ticking = !command.json && crate::shell::tui::terminal::rewrites_stderr_lines();
    let mut line = crate::console::ProgressLine::new();
    let finished = planned
        .run(credentials, interrupt, |scanning| {
            if ticking {
                line.update(&format!("# scanning {}s", scanning.as_secs()));
            }
        })
        .await;
    drop(line);
    let FinishedAnalysis {
        output,
        incomplete,
        export,
    } = finished?;
    // Ctrl-C ends a filter too, unless a file would stay behind.
    if export.is_none() {
        stop_catching_interrupts();
    }
    // An export is kept only once the answer can be printed.
    let lines = match command.json.then(|| json_lines(&output)).transpose() {
        Err(_) if incomplete => return Err(DataError::Incomplete.into()),
        lines => lines?,
    };
    if let Some((file, path)) = export {
        file.as_file().sync_all().map_err(DataError::Io)?;
        file.persist_noclobber(path)
            .map_err(|e| DataError::Io(e.error))?;
    }
    match lines {
        Some(lines) => print_lines(lines),
        None => print_text_result(&output),
    }
    if incomplete {
        return Err(DataError::Incomplete.into());
    }
    Ok(())
}
