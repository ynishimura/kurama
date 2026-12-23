//! `kurama data <WORKSPACE>`, or `--explore`, on a terminal: the table
//! explorer of `tui::database` over CSV, JSONL and Parquet files.
//!
//! Each request of the screen is one `kurama data` request, run by the same
//! [`PlannedAnalysis`]: the same bounds, the same read-only engine, the same
//! check that no input changed meanwhile. The inputs are resolved once before
//! the screen opens, so a missing file or a refused role ends as the CLI's
//! own `error[CODE]` and a prompt for an MFA code is never under the screen.

use std::sync::Arc;

use anyhow::Result;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::adapters::config::Config;
use crate::domain::types::database::{DbColumn, DbEncoding, DbResult, DbStopReason};
use crate::domain::types::dataset::{
    DataArgs, DataError, DataFormat, DataRequest, DataResult, DataSource,
};
use crate::shell::aws_profile_credentials::AssumedRoles;
use crate::shell::cli::commands::data_command::{DataCommand, input_words};
use crate::shell::data_analysis::{FinishedAnalysis, PlannedAnalysis};
use crate::shell::tui::database::browse;
use crate::shell::tui::database::effects::DbAsk;
use crate::shell::tui::database::messages::Answered;
use crate::shell::tui::database::model::{DbSummary, Reads};
use crate::shell::tui::database::runtime::Tables;

pub async fn handle_data_explorer(command: DataCommand, config: Config) -> Result<()> {
    let (request, url_region) = command.read_request()?;
    let files = Files {
        workspace: command.workspace.clone(),
        args: request.args().clone(),
        url_region,
        roles: AssumedRoles::of_config(Arc::new(config.clone())),
        config,
        sources: Vec::new(),
    };
    let opened = files.run(request, std::future::pending()).await?;
    let engine = opened.output.payload.map(|payload| payload.engine);
    let sources = opened.output.meta.sources;
    let signed = sources
        .iter()
        .any(|source| source.path.starts_with("s3://"));
    let summary = DbSummary {
        reads: Reads::Files,
        name: files.name().to_owned(),
        engine: engine.map_or_else(String::new, |engine| {
            format!("{} {}", engine.name, engine.version)
        }),
        database: match sources.as_slice() {
            [source] => source.path.clone(),
            sources => format!("{} sources", sources.len()),
        },
        access: opened
            .output
            .meta
            .aws_profile
            .filter(|_| signed)
            .map(|profile| format!("as {profile}")),
        command: files.command(),
    };
    browse(summary, Files { sources, ..files }).await
}

/// The inputs of the command that opened the explorer.
struct Files {
    workspace: Option<String>,
    /// What every request reads and is bounded by.
    args: DataArgs,
    url_region: Option<String>,
    config: Config,
    /// One role for the whole screen, assumed again when it is about to end.
    roles: AssumedRoles,
    /// The tables, once the inputs were resolved.
    sources: Vec<DataSource>,
}

impl Files {
    fn name(&self) -> &str {
        self.workspace
            .as_deref()
            .or(self.args.from.as_deref())
            .unwrap_or_default()
    }

    /// The region a regional S3 URL named is not in the `s3://` form of it.
    fn command(&self) -> Vec<String> {
        let mut args = self.args.clone();
        if args.region.is_none() && args.s3_source.is_none() {
            args.region = self.url_region.clone();
        }
        input_words(self.workspace.as_deref(), &args)
    }

    fn request(&self, ask: &DbAsk) -> DataRequest {
        let mut args = self.args.clone();
        match ask {
            DbAsk::Tables { .. } => DataRequest::Tables(args),
            DbAsk::Describe { table, .. } => {
                args.table = Some(table.clone());
                DataRequest::Describe(args)
            }
            DbAsk::Preview { table, .. } => {
                args.table = Some(table.clone());
                DataRequest::Preview(args)
            }
            DbAsk::Query { sql } => {
                args.sql = Some(sql.clone());
                DataRequest::Query(args)
            }
        }
    }

    async fn run(
        &self,
        request: DataRequest,
        stop: impl Future<Output = ()> + Send,
    ) -> Result<FinishedAnalysis> {
        let (workspace, region) = (self.workspace.as_deref(), self.url_region.clone());
        PlannedAnalysis::new(workspace, request, region, &self.config, &self.roles)
            .await?
            .run(&self.roles, stop, |_| ())
            .await
    }
}

#[async_trait::async_trait]
impl Tables for Files {
    async fn answer(
        &mut self,
        ask: &DbAsk,
        stops: &mut mpsc::UnboundedReceiver<()>,
    ) -> Result<Answered> {
        if let DbAsk::Tables { .. } = ask {
            return Ok(Answered::Listing {
                result: listing(&self.sources),
                next: None,
            });
        }
        let stop = async {
            let _ = stops.recv().await;
        };
        let finished = self.run(self.request(ask), stop).await?;
        let result = finished.output.payload.and_then(|payload| payload.result);
        Ok(Answered::Rows(
            result.map_or_else(|| listing(&[]), into_table),
        ))
    }

    fn was_stopped(&self, error: &anyhow::Error) -> bool {
        matches!(error.downcast_ref(), Some(DataError::Interrupted(_)))
    }

    async fn close(self) {}
}

/// The sources as a page of the table list. They have no schema.
fn listing(sources: &[DataSource]) -> DbResult {
    let column = |name: &str| DbColumn {
        name: name.to_owned(),
        data_type: None,
        encoding: DbEncoding::Text,
    };
    let rows = sources.iter().map(|source| {
        let format = match source.format {
            Some(DataFormat::Csv) => "csv",
            Some(DataFormat::Jsonl) => "jsonl",
            Some(DataFormat::Parquet) => "parquet",
            None => "table",
        };
        vec![json!(""), json!(source.name), json!(format)]
    });
    DbResult::new(
        vec![column("schema"), column("name"), column("type")],
        rows.collect(),
        None,
        0,
    )
}

/// The engine's rows as the table explorer shows them: text or NULL.
fn into_table(result: DataResult) -> DbResult {
    let columns = result.columns.into_iter().map(|column| DbColumn {
        name: column.name,
        data_type: Some(column.data_type),
        encoding: DbEncoding::Text,
    });
    let as_text = |value: Value| match value {
        Value::Null | Value::String(_) => value,
        other => Value::String(other.to_string()),
    };
    let rows = result.rows.into_iter();
    DbResult::new(
        columns.collect(),
        rows.map(|row| row.into_iter().map(as_text).collect())
            .collect(),
        result.stop_reason.map(|reason| match reason.as_str() {
            "max_rows" => DbStopReason::MaxRows,
            _ => DbStopReason::MaxResultBytes,
        }),
        result.result_bytes,
    )
}
