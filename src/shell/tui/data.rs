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
    let files = Files::of(command.workspace.clone(), &request, url_region, config);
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
            [_] if files.workspace.is_none() => files.name().to_owned(),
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
    let screen = files.config.tui.clone();
    browse(summary, Files { sources, ..files }, &screen).await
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
    fn of(
        workspace: Option<String>,
        request: &DataRequest,
        url_region: Option<String>,
        config: Config,
    ) -> Self {
        Self {
            workspace,
            args: request.args().clone(),
            url_region,
            roles: AssumedRoles::of_config(Arc::new(config.clone())),
            config,
            sources: Vec::new(),
        }
    }

    fn name(&self) -> &str {
        self.workspace
            .as_deref()
            .or(self.args.from.as_deref())
            .unwrap_or_default()
    }

    /// The region a regional S3 URL named is not in the `s3://` form of it. An
    /// `[s3.*]` that names one comes before the URL's.
    fn command(&self) -> Vec<String> {
        let mut args = self.args.clone();
        let source = args.s3_source.as_ref().and_then(|s| self.config.s3.get(s));
        if args.region.is_none() && source.is_none_or(|source| source.region.is_none()) {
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
        let planned =
            PlannedAnalysis::new(workspace, request, region, &self.config, &self.roles).await?;
        let mut stop = std::pin::pin!(stop);
        let credentials = tokio::select! {
            credentials = planned.assume_role(&self.roles) => credentials?,
            () = &mut stop => return Err(planned.interrupted()),
        };
        planned.run(credentials, stop, |_| ()).await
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
        let meta = &finished.output.meta;
        let lines = meta.lines_not_read();
        let comments = meta.comments_not_read();
        let notes: Vec<_> = [
            lines.map(|note| format!("{note}; set header to refuse it")),
            comments.map(|note| format!("{note}; set delimiter to read everything")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let result = finished.output.payload.and_then(|payload| payload.result);
        Ok(Answered::Rows(
            result.map_or_else(|| listing(&[]), into_table),
            (!notes.is_empty()).then(|| notes.join("; ")),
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
        storage: None,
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
        encoding: match column.data_type.as_str() {
            "Binary" => DbEncoding::Base64,
            _ => DbEncoding::Text,
        },
        data_type: Some(column.data_type),
        storage: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn files(args: DataArgs) -> Files {
        let config = Config::parse(
            "[s3.bare]\naws_profile = \"dev\"\n\n\
             [s3.regional]\naws_profile = \"dev\"\nregion = \"us-west-2\"\n",
        )
        .unwrap();
        let request = DataRequest::Tables(args);
        Files::of(None, &request, Some("eu-west-1".into()), config)
    }

    /// Every request of the screen keeps what bounds the command.
    #[test]
    fn data_explorer_requests_keep_the_inputs_and_the_limits() {
        let files = files(DataArgs {
            from: Some("./orders.csv".into()),
            max_rows: Some(7),
            ..DataArgs::default()
        });
        let (schema, table) = (String::new(), "data".to_owned());
        for ask in [
            DbAsk::Tables { after: None },
            DbAsk::Describe {
                schema: schema.clone(),
                table: table.clone(),
            },
            DbAsk::Preview { schema, table },
            DbAsk::Query {
                sql: "SELECT 1".into(),
            },
        ] {
            let request = files.request(&ask);
            let args = request.args();
            assert_eq!(args.from.as_deref(), Some("./orders.csv"));
            assert_eq!(args.max_rows, Some(7));
            let on_a_table = matches!(ask, DbAsk::Describe { .. } | DbAsk::Preview { .. });
            assert_eq!(args.table.is_some(), on_a_table);
            assert_eq!(args.sql.is_some(), matches!(ask, DbAsk::Query { .. }));
        }
    }

    /// `s3://` has no place for the region the URL named, so the command says it.
    #[test]
    fn data_explorer_command_names_the_region_of_the_url() {
        let files = files(DataArgs {
            from: Some("s3://bucket/a.csv".into()),
            ..DataArgs::default()
        });
        let command = files.command().join(" ");
        assert!(command.contains("--region eu-west-1"), "{command}");
        for (section, named) in [("bare", true), ("regional", false)] {
            let files = self::files(DataArgs {
                from: Some("s3://bucket/a.csv".into()),
                s3_source: Some(section.into()),
                ..DataArgs::default()
            });
            let command = files.command().join(" ");
            assert_eq!(command.contains("--region"), named, "{command}");
        }
    }

    /// The engine's bytes arrive as base64 and are named so, which keeps them
    /// out of a chart and of the smallest and largest value of a summary.
    #[test]
    fn data_explorer_binary_columns_are_base64() {
        use crate::domain::types::dataset::DataColumn;
        let column = |data_type: &str| DataColumn {
            name: data_type.into(),
            data_type: data_type.into(),
        };
        let table = into_table(DataResult {
            columns: ["Binary", "Utf8"].map(column).into(),
            rows: vec![],
            row_count: 0,
            truncated: false,
            stop_reason: None,
            result_bytes: 0,
        });
        let encodings: Vec<_> = table.columns.iter().map(|c| c.encoding).collect();
        assert_eq!(encodings, [DbEncoding::Base64, DbEncoding::Text]);
    }

    /// The grid draws and copies text: a number keeps its digits, NULL stays
    /// apart from the word, and a cut result still says what cut it.
    #[test]
    fn data_explorer_rows_are_text_or_null() {
        use crate::domain::types::dataset::DataColumn;
        let result = |stop_reason: &str| DataResult {
            columns: vec![DataColumn {
                name: "amount".into(),
                data_type: "DECIMAL(4,2)".into(),
            }],
            rows: vec![
                vec![json!(12)],
                vec![json!("10.00")],
                vec![Value::Null],
                vec![json!([1, 2])],
            ],
            row_count: 4,
            truncated: true,
            stop_reason: Some(stop_reason.into()),
            result_bytes: 9,
        };
        let table = into_table(result("max_rows"));
        assert_eq!(
            table.rows.concat(),
            [json!("12"), json!("10.00"), Value::Null, json!("[1,2]")]
        );
        assert_eq!(table.columns[0].data_type.as_deref(), Some("DECIMAL(4,2)"));
        assert!(matches!(table.stop_reason(), Some(DbStopReason::MaxRows)));
        let table = into_table(result("max_result_bytes"));
        assert!(matches!(
            table.stop_reason(),
            Some(DbStopReason::MaxResultBytes)
        ));
    }
}
