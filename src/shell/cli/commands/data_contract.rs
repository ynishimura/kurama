//! Offline data capability schema and configured workspace status; no engine or credential lookup.
use crate::{
    adapters::config::Config,
    domain::types::dataset::{DataLimits, DataOperation, DataOutput, DataRequest},
};
use serde_json::{Value, json};

#[cfg(test)]
#[path = "data_contract_tests.rs"]
mod tests;

pub fn capabilities() -> Value {
    json!({"schema_version": 1, "kind":"data", "request_operations": DataOperation::REQUESTS, "result_operations": DataOperation::RESULTS,
        "operation_modifiers": {"explain":"query with args.explain = true", "export":"query with args.export set"},
        "request_schema": schemars::schema_for!(DataRequest), "result_schema": result_schema(),
        "defaults": DataLimits::default(), "preview_default_rows":100,
        "side_effects":{"tables":"read input metadata", "describe":"read input metadata, and every row of a SQLite table", "preview":"read inputs, and the first rows alone of a SQLite table", "summary":"scan inputs", "query":"scan inputs", "explain":"read input metadata, and every row of a SQLite table", "export":"scan inputs and create a local file", "dry_run":"none"},
        "examples":[{"operation":"query","args":{"from":["orders.csv"], "sql":"SELECT count(*) AS count FROM data", "max_rows":100}}, {"operation":"query","args":{"from":["events.csv","shop.db"], "sql":"SELECT c.name, count(*) AS n FROM events e JOIN shop.customers c ON c.id = e.customer_id GROUP BY c.name"}}],
        "capabilities":{"local":cfg!(feature = "analytics"),"s3":cfg!(feature = "analytics"),"tui":cfg!(feature = "analytics"),"s3_explorer":false},
        "input_formats":["csv","jsonl","ndjson","parquet","sqlite"], "gzip_input_formats":["csv","jsonl","ndjson"],
        "tables":"one file given by its path is the table data, and the same table under its own name: FROM orders for orders.csv, FROM \"order.2026-08\" in quotes where SQL needs them; several files of a glob are the table data only. A table of a local SQLite file is behind the name of that file, FROM shop.customers for shop.db. With several inputs each has its own name only: kurama data events.csv shop.db. --tables lists the names",
        "input_syntax":{"positional":"a path/glob, s3 URI or S3 HTTPS URL is shorthand for --from, and there can be several; otherwise one workspace name", "ad_hoc_default_operation":"preview", "optional_table":"describe/preview/summary select the table when exactly one exists", "s3_https":"convert standard AWS S3 object URLs to s3:// and discard query credentials; use an explicit AWS profile or S3 source; versionId, partNumber and glob characters in URL keys are unsupported", "signed_url_input":"use --request - to keep the URL out of argv; never store signed URLs in workspace configuration"},
        "cells":"a number is a JSON number with every digit, NULL is null, a boolean is true or false, any other value is a string; NaN and the infinities are the strings NaN, inf and -inf. A list, a struct or a map is its JSON in a string: select the element in SQL, or use fromjson. --jq prints the digits of a number and compares by value: an integer exactly, one with a fraction as a 64-bit float, so compare one of more than 15 digits in SQL. A JSON parser may round such a number too",
        "output_options":{"jq":"--jq FILTER implies --json and prints a line for each result, a string raw; incomplete queries and byte limits exit nonzero; row-limited previews succeed"},
        "result_envelope":{"schema_version":1,"kind":"data","operation":"operation name","target":"workspace name or ad-hoc","meta":"effective limits, sources, bounded inputs, observed_at, input_count, input_bytes, inputs_omitted, returned_rows, returned_result_bytes, consistency, next_actions","engine":"name and version","elapsed_ms":"integer"},
        "error_schema": crate::shell::cli::client_error::schema()})
}

fn result_schema() -> Value {
    serde_json::to_value(schemars::schema_for!(DataOutput)).expect("data output schema serializes")
}

/// Configuration-only data status; no engine or credentials have been opened.
#[derive(Debug, Clone)]
pub struct DataStatusRow {
    pub name: String,
    pub sources: Vec<crate::domain::types::dataset::DataSource>,
    pub aws_profile: Option<String>,
    pub region: Option<String>,
}

pub fn status_rows(config: &Config, name: Option<&str>) -> Vec<DataStatusRow> {
    config
        .data
        .iter()
        .filter(|(workspace, _)| name.is_none_or(|name| *workspace == name))
        .map(|(name, workspace)| {
            let source = workspace
                .s3_source
                .as_ref()
                .and_then(|name| config.s3.get(name));
            DataStatusRow {
                name: name.clone(),
                sources: workspace.sources.clone(),
                aws_profile: workspace
                    .aws_profile
                    .as_ref()
                    .or(source.map(|source| &source.aws_profile))
                    .cloned(),
                region: workspace
                    .region
                    .as_ref()
                    .or(source.and_then(|source| source.region.as_ref()))
                    .cloned(),
            }
        })
        .collect()
}

pub fn print_status(config: &Config, name: Option<&str>, json: bool) -> anyhow::Result<()> {
    let rows: Vec<_> = status_rows(config, name)
        .into_iter()
        .map(super::status::StatusRow::Data)
        .collect();
    if name.is_some() && rows.is_empty() {
        return Err(crate::domain::types::dataset::DataError::Invalid(
            crate::domain::types::dataset::InvalidInput::UnknownWorkspace,
        )
        .into());
    }
    super::status::print_rows(&rows, crate::adapters::clock::now(), json)
}
