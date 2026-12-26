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

mod answer;
pub mod ask;
#[cfg(test)]
pub mod ask_fixtures;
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

use crate::adapters::closing::finish_before_exit;
use crate::adapters::config::tui::TuiConfig;
use crate::adapters::config::{Config, DbConnection, DbEngine};
use crate::adapters::database::DbSession;
use crate::domain::functions::ask_prompt::{Dialect, SqlEngine};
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
    let session = DbSession::open(target.clone(), connection.limits(), false).await?;
    let engine = session.engine();
    let version = engine.server_version.as_deref();
    let database = connection.database();
    let dialect = match &connection {
        DbConnection::Server(server) => match server.engine {
            DbEngine::Mysql => Dialect::new(SqlEngine::Mysql, version, Some(&database)),
            _ if server.aurora_dsql => Dialect::new(SqlEngine::AuroraDsql, version, None),
            _ => Dialect::new(SqlEngine::Postgresql, version, None),
        },
        DbConnection::Sqlite(_) => Dialect::new(SqlEngine::Sqlite, version, Some("main")),
    };
    let summary = DbSummary {
        dialect,
        max_rows: connection.limits().max_rows,
        reads: Reads::Database,
        command: vec!["kurama".into(), "db".into(), name.to_owned()],
        name: name.to_owned(),
        engine: match engine.server_version {
            Some(version) => format!("{} {version}", engine.name),
            None => engine.name,
        },
        database,
        access: tunnel
            .as_ref()
            .map(|tunnel| format!("via ssm {}", tunnel.instance_id)),
    };
    let connected = Connected {
        target,
        session: Some(session),
        tunnel,
        limits: connection.limits().clone(),
    };
    browse(summary, connected, &config.tui).await
}

/// Show the tables until the person leaves. Whatever ended the screen, the
/// running statement is stopped (its stop signal goes with the screen) and
/// what it read from is closed. A network can hold that up, so only
/// the exit waits for it, and not for long.
pub async fn browse(
    summary: DbSummary,
    tables: impl Tables + 'static,
    config: &TuiConfig,
) -> Result<()> {
    let (mut app, channels) = DbRuntime::new(DbModel::new(summary), config);
    finish_before_exit(serve(tables, channels));
    Ok(TuiSession::new(config)?.run(&mut app).await?)
}
