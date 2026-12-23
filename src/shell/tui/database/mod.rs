//! `kurama db <DB>` on a terminal: the database explorer. Its screen shows
//! tables whatever they are read from; `tui::data` opens it on files.
//!
//! The same TEA shape as the API explorer (`explorer/`): `update` and `view`
//! are pure, `runtime` runs the effects. Everything that can fail before a
//! person has anything to look at -- the secrets, the tunnel, the first
//! connection -- happens here, before the screen opens, so it ends as the
//! CLI's own `error[CODE]` and a 1Password prompt is never under the
//! alternate screen. The connection and the tunnel are closed however the
//! screen ends.

#[cfg(test)]
pub mod chart_fixtures;
pub mod effects;
pub mod grid_render;
pub mod grid_view;
pub mod messages;
pub mod model;
pub mod runtime;
mod statement;
#[cfg(test)]
pub mod testing;
pub mod update;
pub mod view;

use anyhow::Result;

use crate::adapters::config::tui::TuiConfig;
use crate::adapters::config::{Config, DbConnection};
use crate::adapters::database::DbSession;
use crate::shell::db_connection::open_target;
use crate::shell::tui::session::TuiSession;
use model::{DbModel, DbSummary, Reads};
use runtime::{Connected, DbRuntime, Tables, serve};

pub async fn handle_db_explorer(
    name: &str,
    connection: DbConnection,
    config: &Config,
) -> Result<()> {
    let (target, tunnel) = open_target(&connection, config).await?;
    let session = match DbSession::open(target.clone(), false).await {
        Ok(session) => session,
        Err(error) => {
            if let Some(tunnel) = tunnel {
                tunnel.close().await;
            }
            return Err(error.into());
        }
    };
    let engine = session.engine();
    let summary = DbSummary {
        reads: Reads::Database,
        command: vec!["kurama".into(), "db".into(), name.to_owned()],
        name: name.to_owned(),
        engine: match engine.server_version {
            Some(version) => format!("{} {version}", engine.name),
            None => engine.name,
        },
        database: connection.database(),
        access: tunnel
            .as_ref()
            .map(|tunnel| format!("via ssm {}", tunnel.instance_id)),
    };
    let connected = Connected {
        target,
        session: Some(session),
        limits: connection.limits().clone(),
    };
    let shown = browse(summary, connected, &config.tui).await;
    if let Some(tunnel) = tunnel {
        tunnel.close().await;
    }
    shown
}

/// Show the tables until the person leaves. Whatever ended the screen, the
/// running statement is stopped (the task reads the closed stop channel as a
/// stop) and what it read from is closed.
pub async fn browse(
    summary: DbSummary,
    tables: impl Tables + 'static,
    config: &TuiConfig,
) -> Result<()> {
    let (mut app, channels) = DbRuntime::new(DbModel::new(summary));
    let worker = tokio::spawn(serve(tables, channels));
    let shown = match TuiSession::new(config) {
        Ok(mut screen) => screen.run(&mut app).await,
        Err(error) => Err(error),
    };
    drop(app);
    let _ = worker.await;
    Ok(shown?)
}
