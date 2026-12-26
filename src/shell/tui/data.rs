//! `kurama data <WORKSPACE>`, or `--explore`, on a terminal: the table
//! explorer of `tui::database` over CSV, JSONL, Parquet and SQLite files.
//!
//! Each request of the screen is one `kurama data` request, run by the same
//! [`PlannedAnalysis`]: the same bounds, the same read-only engine, the same
//! check that no input changed meanwhile. The inputs are resolved once before
//! the screen opens, so a missing file or a refused role ends as the CLI's
//! own `error[CODE]` and a prompt for an MFA code is never under the screen.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

use anyhow::Result;

use crate::adapters::config::Config;
use crate::domain::functions::ask_prompt::{AskedColumn, Dialect, SqlEngine};
use crate::domain::functions::terminal_text::one_line;
use crate::domain::types::database::{DbColumn, DbEncoding, DbResult, DbStopReason};
use crate::domain::types::dataset::{
    DataArgs, DataError, DataFormat, DataOutput, DataRequest, DataResult, DataSource,
};
use crate::domain::types::{CellValue, TableName};
use crate::shell::aws_profile_credentials::AssumedRoles;
use crate::shell::cli::commands::data_command::{DataCommand, input_words};
use crate::shell::data_analysis::{FinishedAnalysis, PlannedAnalysis};
use crate::shell::tui::database::browse;
use crate::shell::tui::database::effects::DbAsk;
use crate::shell::tui::database::messages::Answered;
use crate::shell::tui::database::model::{DbSummary, ReadColumns, Reads};
use crate::shell::tui::database::runtime::Tables;
use crate::shell::tui::session::StopSignal;

pub async fn handle_data_explorer(command: DataCommand, config: Config) -> Result<()> {
    let (request, url_region) = command.read_request()?;
    let files = Files::of(command.workspace.clone(), &request, url_region, config);
    let opened = files.run(request, None, std::future::pending()).await?;
    let engine = opened.output.payload.map(|payload| payload.engine);
    let version = engine.as_ref().map(|engine| engine.version.as_str());
    let dialect = Dialect::new(SqlEngine::DuckDb, version, None);
    let max_rows = opened.output.meta.limits.max_rows;
    let sources = opened.output.meta.sources;
    let signed = sources
        .iter()
        .any(|source| source.path.starts_with("s3://"));
    let summary = DbSummary {
        reads: Reads::Files,
        name: files.name(),
        engine: engine.map_or_else(String::new, |engine| {
            format!("{} {}", engine.name, engine.version)
        }),
        database: match sources.as_slice() {
            [_] if files.workspace.is_none() => files.name(),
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
        dialect,
        max_rows,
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

    fn name(&self) -> String {
        let inputs = || self.args.from.join(", ");
        self.workspace.clone().unwrap_or_else(inputs)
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
            // The columns are a request for each table: `columns_of`.
            DbAsk::Tables { .. } | DbAsk::Columns { .. } => DataRequest::Tables(args),
            DbAsk::Describe { schema, table } => {
                args.table = Some(TableName::listed(schema, table).sql());
                DataRequest::Describe(args)
            }
            DbAsk::Preview { schema, table } => {
                args.table = Some(TableName::listed(schema, table).sql());
                DataRequest::Preview(args)
            }
            DbAsk::Query { sql } => {
                args.sql = Some(sql.clone());
                DataRequest::Query(args)
            }
        }
    }

    /// Run it on all sources, or on the one that is named.
    async fn run(
        &self,
        request: DataRequest,
        source: Option<&str>,
        stop: impl Future<Output = ()> + Send,
    ) -> Result<FinishedAnalysis> {
        let (workspace, region) = (self.workspace.as_deref(), self.url_region.clone());
        let mut planned =
            PlannedAnalysis::new(workspace, request, region, &self.config, &self.roles).await?;
        if let Some(source) = source {
            planned.keep_source(source);
        }
        let mut stop = std::pin::pin!(stop);
        let credentials = tokio::select! {
            credentials = planned.assume_role(&self.roles) => credentials?,
            () = &mut stop => return Err(planned.interrupted()),
        };
        planned.run(credentials, stop, |_| ()).await
    }

    /// The columns of each table, with nothing but its own source opened: that
    /// is all a request reads, and one that cannot be read keeps none back.
    async fn columns_of(
        &self,
        tables: &[(String, String)],
        mut stop: Pin<&mut (impl Future<Output = ()> + Send)>,
    ) -> Result<Vec<ReadColumns>> {
        let mut unread: HashMap<&str, String> = HashMap::new();
        let mut columns = Vec::new();
        for (schema, table) in tables {
            let source = if schema.is_empty() { table } else { schema };
            if let Some(reason) = unread.get(source.as_str()) {
                columns.push(Err(reason.clone()));
                continue;
            }
            let request = self.request(&DbAsk::Describe {
                schema: schema.clone(),
                table: table.clone(),
            });
            let read = self.run(request, Some(source), stop.as_mut()).await;
            columns.push(match read {
                Ok(described) => Ok(asked_columns(table, described.output)),
                Err(error) => match error.downcast_ref() {
                    None | Some(DataError::Interrupted(_)) => return Err(error),
                    Some(_) => {
                        let reason = one_line(&format!("{error:#}"));
                        unread.insert(source, reason.clone());
                        Err(reason)
                    }
                },
            });
        }
        Ok(columns)
    }
}

#[async_trait::async_trait]
impl Tables for Files {
    async fn answer(&mut self, ask: &DbAsk, stop: StopSignal) -> Result<Answered> {
        if let DbAsk::Tables { .. } = ask {
            return Ok(Answered::Listing {
                result: listing(&self.sources),
                next: None,
            });
        }
        let stop = async {
            let _ = stop.await;
        };
        if let DbAsk::Columns { tables } = ask {
            let columns = self.columns_of(tables, std::pin::pin!(stop)).await?;
            return Ok(Answered::Columns(columns));
        }
        let finished = self.run(self.request(ask), None, stop).await?;
        let meta = &finished.output.meta;
        let lines = meta.lines_not_read();
        let comments = meta.guessed_comments();
        let dates = meta.guessed_dates();
        let mixed = meta.mixed_columns();
        let notes: Vec<_> = [
            lines.map(|note| format!("{note}; set header to refuse it")),
            comments.map(|note| format!("{note}; set comment to \"\" to read them")),
            dates.map(|note| format!("{note}; set date_format or timestamp_format to decide it")),
            mixed.map(|note| format!("{note}; TRY_CAST makes one a number")),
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

/// The tables of the sources as a page of the table list.
fn listing(sources: &[DataSource]) -> DbResult {
    let column = |name: &str| DbColumn {
        name: name.to_owned(),
        data_type: None,
        encoding: None,
        storage: None,
    };
    let rows = sources.iter().flat_map(|source| {
        let format = match source.format {
            Some(DataFormat::Csv) => "csv",
            Some(DataFormat::Jsonl) => "jsonl",
            Some(DataFormat::Parquet) => "parquet",
            Some(DataFormat::Sqlite) => "sqlite",
            None => "table",
        };
        let is_listed = |table: &TableName| source.alias.as_ref() != Some(&table.name);
        let tables = source.table_names().into_iter().filter(is_listed);
        tables.map(move |table| {
            let schema = table.sqlite_file.unwrap_or_default();
            vec![schema.into(), table.name.into(), format.into()]
        })
    });
    DbResult::new(
        vec![column("schema"), column("name"), column("type")],
        rows.collect(),
        None,
        0,
    )
}

/// The columns of a described `table`, and which of them the engine reads as text.
fn asked_columns(table: &str, described: DataOutput) -> Vec<AskedColumn> {
    let sources = described.meta.sources.iter();
    let mixed: Vec<_> = sources.flat_map(|source| &source.mixed_columns).collect();
    let result = described.payload.and_then(|payload| payload.result);
    let rows = result.map(|result| result.rows).unwrap_or_default();
    let column = |row: &Vec<CellValue>| {
        let text = |at: usize| row.get(at).and_then(CellValue::as_str).map(str::to_owned);
        let name = text(0).unwrap_or_default();
        match mixed.contains(&&format!("{table}.{name}")) {
            true => AskedColumn::mixed(name, text(1)),
            false => AskedColumn {
                name,
                data_type: text(1),
                note: None,
            },
        }
    };
    rows.iter().map(column).collect()
}

/// The engine's answer as the table explorer takes it.
fn into_table(result: DataResult) -> DbResult {
    let columns = result.columns.into_iter().map(|column| DbColumn {
        name: column.name,
        encoding: (column.data_type == "Binary").then_some(DbEncoding::Base64),
        data_type: Some(column.data_type),
        storage: None,
    });
    DbResult::new(
        columns.collect(),
        result.rows,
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

    /// One file is gone since the screen opened, and the other is read.
    #[tokio::test]
    async fn data_explorer_reads_the_columns_of_the_files_that_are_there() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name).display().to_string();
        std::fs::write(path("orders.csv"), "id,placed\n1,2026-12-27\n").unwrap();
        std::fs::write(path("gone.csv"), "id\n1\n").unwrap();
        let mut files = files(DataArgs {
            from: vec![path("gone.csv"), path("orders.csv")],
            ..DataArgs::default()
        });
        std::fs::remove_file(path("gone.csv")).unwrap();
        let tables = ["gone", "orders"].map(|name| (String::new(), name.to_owned()));
        let ask = DbAsk::Columns {
            tables: tables.to_vec(),
        };
        let (_running, stop) = tokio::sync::oneshot::channel();
        let Ok(Answered::Columns(columns)) = files.answer(&ask, stop).await else {
            panic!("the columns are read");
        };
        let [Err(reason), Ok(orders)] = columns.as_slice() else {
            panic!("one of them is there: {columns:?}");
        };
        assert!(reason.contains("gone.csv"), "{reason}");
        let named: Vec<_> = orders
            .iter()
            .map(|column| (column.name.as_str(), column.data_type.as_deref()))
            .collect();
        assert_eq!(named, [("id", Some("BIGINT")), ("placed", Some("DATE"))]);
    }

    /// Every request of the screen keeps what bounds the command.
    #[test]
    fn data_explorer_requests_keep_the_inputs_and_the_limits() {
        let files = files(DataArgs {
            from: vec!["./orders.csv".into()],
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
            assert_eq!(args.from, ["./orders.csv"]);
            assert_eq!(args.max_rows, Some(7));
            let on_a_table = matches!(ask, DbAsk::Describe { .. } | DbAsk::Preview { .. });
            assert_eq!(args.table.is_some(), on_a_table);
            assert_eq!(args.sql.is_some(), matches!(ask, DbAsk::Query { .. }));
        }
    }

    /// A table of a SQLite file is asked for behind the name of that file, and a file
    /// is listed once, though it has two names.
    #[test]
    fn data_explorer_lists_the_tables_of_a_sqlite_file_under_its_name() {
        let source = |json| serde_json::from_value::<DataSource>(json).unwrap();
        let mut events = source(serde_json::json!({"name": "data", "path": "events.csv"}));
        events.alias = Some("events".into());
        let mut shop =
            source(serde_json::json!({"name": "shop", "path": "shop.db", "format": "sqlite"}));
        shop.tables = vec!["customers".into()];
        let listed = listing(&[events, shop]);
        assert_eq!(
            listed.rows,
            [["", "data", "table"], ["shop", "customers", "sqlite"]].map(|row| row.map(Into::into))
        );
        let request = files(DataArgs::default()).request(&DbAsk::Preview {
            schema: "shop".into(),
            table: "customers".into(),
        });
        let table = request.args().table.as_deref();
        assert_eq!(table, Some("\"shop\".\"customers\""));
    }

    /// `s3://` has no place for the region the URL named, so the command says it.
    #[test]
    fn data_explorer_command_names_the_region_of_the_url() {
        let files = files(DataArgs {
            from: vec!["s3://bucket/a.csv".into()],
            ..DataArgs::default()
        });
        let command = files.command().join(" ");
        assert!(command.contains("--region eu-west-1"), "{command}");
        for (section, named) in [("bare", true), ("regional", false)] {
            let files = self::files(DataArgs {
                from: vec!["s3://bucket/a.csv".into()],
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
        assert_eq!(encodings, [Some(DbEncoding::Base64), None]);
    }

    /// The type of a column stays beside its cells, and a cut result still says
    /// what cut it.
    #[test]
    fn data_explorer_keeps_the_types_and_what_cut_the_rows() {
        use crate::domain::types::dataset::DataColumn;
        let result = |stop_reason: &str| DataResult {
            columns: vec![DataColumn {
                name: "amount".into(),
                data_type: "DECIMAL(4,2)".into(),
            }],
            rows: vec![vec![CellValue::number("10.00".into())]],
            row_count: 1,
            truncated: true,
            stop_reason: Some(stop_reason.into()),
            result_bytes: 9,
        };
        let table = into_table(result("max_rows"));
        assert_eq!(table.rows[0][0].as_str(), Some("10.00"));
        assert_eq!(table.columns[0].data_type.as_deref(), Some("DECIMAL(4,2)"));
        assert!(matches!(table.stop_reason(), Some(DbStopReason::MaxRows)));
        let table = into_table(result("max_result_bytes"));
        assert!(matches!(
            table.stop_reason(),
            Some(DbStopReason::MaxResultBytes)
        ));
    }
}
