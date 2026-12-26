//! One file analysis from its request to its result: settle the inputs, scan
//! them in DuckDB, and check that no input changed meanwhile. `kurama data`
//! and the data explorer run the same one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;

use crate::adapters::aws::s3_data;
use crate::adapters::closing::finish_before_exit;
use crate::adapters::config::Config;
use crate::adapters::data_inputs;
use crate::adapters::duckdb::connection::Cancellation;
use crate::adapters::duckdb::{self, Analysis, S3Access, ScannedColumns};
use crate::domain::functions::parquet_advice;
use crate::domain::types::dataset::{
    DataError, DataFormat, DataKind, DataMeta, DataOperation, DataOutput, DataPayload, DataRequest,
    DataSource, InvalidInput, NextAction, RegionSource,
};
use crate::domain::types::limits::INPUT_LIST;
use crate::domain::types::{Credentials, Profile};
use crate::ports::AwsProfileCredentials;
use crate::shell::cli::commands::data_plan::{Plan, plan};

/// A request with everything it reads settled. No input was opened and no
/// role assumed for it.
pub struct PlannedAnalysis {
    target: String,
    request: DataRequest,
    plan: Plan,
    /// The profile that signs, for an input on S3.
    profile: Option<Profile>,
    /// A named region is read as it is. Otherwise the profile's region only
    /// says where the first call is signed, and the bucket corrects it.
    named_region: bool,
    started: Instant,
}

/// What an analysis ended with.
pub struct FinishedAnalysis {
    pub output: DataOutput,
    /// The result is a part of the answer.
    pub incomplete: bool,
    /// The exported file, which is not at its destination yet.
    pub export: Option<(tempfile::NamedTempFile, PathBuf)>,
}

impl PlannedAnalysis {
    pub async fn new(
        workspace: Option<&str>,
        request: DataRequest,
        url_region: Option<String>,
        config: &Config,
        roles: &dyn AwsProfileCredentials,
    ) -> anyhow::Result<Self> {
        let started = Instant::now();
        let mut plan = plan(workspace, &request, url_region, config)?;
        // The tables of a SQLite file are known once it is open.
        let is_sqlite = |source: &DataSource| source.format == Some(DataFormat::Sqlite);
        if !plan.sources.iter().any(is_sqlite) {
            request.selected_table(&plan.sources)?;
        }
        let needs_s3 = plan.sources.iter().any(|s| s.path.starts_with("s3://"));
        let named_region = plan.region.is_some();
        let profile = if needs_s3 {
            let name = plan
                .aws_profile
                .as_ref()
                .ok_or(DataError::Invalid(InvalidInput::S3CredentialsRequired))?;
            let profile = roles.load_profile(name).await?;
            plan.region = plan
                .region
                .or_else(|| profile.region_raw().map(str::to_owned));
            if plan.region.is_none() {
                return Err(DataError::Invalid(InvalidInput::S3RegionRequired).into());
            }
            Some(profile)
        } else {
            None
        };
        Ok(Self {
            target: workspace.unwrap_or("ad-hoc").to_owned(),
            request,
            plan,
            profile,
            named_region,
            started,
        })
    }

    /// Read this source alone: the others are not opened for a request about it.
    pub fn keep_source(&mut self, name: &str) {
        self.plan.sources.retain(|source| source.name == name);
    }

    /// The envelope before anything ran, as `--dry-run` prints it.
    pub fn output(&self) -> DataOutput {
        let mut output = DataOutput {
            schema_version: 1,
            kind: DataKind::Data,
            operation: self.request.operation(),
            target: self.target.clone(),
            meta: DataMeta::planned(
                self.plan.sources.clone(),
                self.plan.limits.clone(),
                self.plan.aws_profile.clone(),
                self.plan.region.clone(),
            ),
            dry_run: None,
            payload: None,
            elapsed_ms: None,
        };
        if self.plan.region.is_some() {
            output.meta.region_source = Some(if self.named_region {
                RegionSource::Named
            } else {
                RegionSource::Profile
            });
        }
        output
    }

    /// The credentials an input on S3 is read with. Waiting for them can take
    /// a person, and leaves nothing to stop.
    pub async fn assume_role(
        &self,
        roles: &dyn AwsProfileCredentials,
    ) -> anyhow::Result<Option<Credentials>> {
        let Some(profile) = &self.profile else {
            return Ok(None);
        };
        let credentials = roles.assume_role(profile).await?;
        if credentials.is_expired(crate::adapters::clock::now()) {
            return Err(DataError::S3Rejected("ExpiredToken".into()).into());
        }
        Ok(Some(credentials))
    }

    /// What stopping it before `run` ends it with.
    pub fn interrupted(&self) -> anyhow::Error {
        DataError::Interrupted(ScannedColumns::default().context(self.started)).into()
    }

    /// Run it with the credentials of `assume_role`. `stop` ends it with
    /// `DataError::Interrupted` at any point, and `each_second` hears how long
    /// the engine has been scanning.
    pub async fn run(
        self,
        credentials: Option<Credentials>,
        stop: impl Future<Output = ()>,
        mut each_second: impl FnMut(Duration),
    ) -> anyhow::Result<FinishedAnalysis> {
        let mut output = self.output();
        let Self {
            request,
            plan,
            named_region,
            started: start,
            ..
        } = self;
        let mut stop = pin!(stop);
        // Filled in by the worker once the statement is parsed, so a wait that
        // ends early can still name the columns it was reading.
        let scanned = Arc::new(ScannedColumns::default());
        let mut clients = match (&credentials, &plan.region) {
            (Some(credentials), Some(region)) => Some(s3_data::BucketClients::new(
                credentials,
                region,
                !named_region,
                plan.limits.query_timeout_secs,
            )),
            _ => None,
        };
        let deadline =
            tokio::time::Instant::now() + Duration::from_secs(plan.limits.query_timeout_secs);
        let setup = async {
            let mut files = vec![];
            let mut examined = 0;
            for source in &plan.sources {
                let found = if source.path.starts_with("s3://") {
                    let clients = clients.as_mut().expect("an S3 input has credentials");
                    s3_data::resolve(clients, source, &plan.limits, &mut examined).await?
                } else {
                    data_inputs::resolve_local(source, &plan.limits, &mut examined)?
                };
                files.extend(found);
                data_inputs::validate_inputs(&files, &plan.sources, &plan.limits, &request)?;
            }
            Ok::<_, anyhow::Error>(files)
        };
        let files = tokio::select! {
            result = tokio::time::timeout_at(deadline, setup) => result.map_err(|_| DataError::Timeout(scanned.context(start)))??,
            () = &mut stop => return Err(DataError::Interrupted(scanned.context(start)).into()),
        };
        let s3 = match (credentials, &clients) {
            (Some(credentials), Some(clients)) => {
                output.meta.region = read_regions(clients.regions());
                if !named_region {
                    output.meta.region_source = Some(RegionSource::Bucket);
                }
                Some(S3Access {
                    credentials,
                    regions: clients.regions().clone(),
                    #[cfg(feature = "test-fakes")]
                    endpoint: std::env::var("KURAMA_TEST_S3_ENDPOINT")
                        .ok()
                        .map(|s| s.trim_start_matches("http://").to_owned()),
                })
            }
            _ => None,
        };
        output.meta.input_count = Some(files.len());
        output.meta.input_bytes = Some(files.iter().map(|f| f.size).sum());
        let (listed, omitted) = INPUT_LIST.split(&files);
        output.meta.inputs = Some(listed.to_vec());
        output.meta.inputs_omitted = Some(omitted);
        output.meta.observed_at = Some(crate::adapters::clock::now().to_rfc3339());
        let cancel = Arc::new(Cancellation::default());
        let worker_cancel = cancel.clone();
        let analysis = Analysis {
            sources: plan.sources,
            files: files.clone(),
            limits: plan.limits,
            request,
            s3,
        };
        let worker_scanned = scanned.clone();
        let _stop_when_dropped = StopOnDrop(cancel.clone());
        let (running, ended) = oneshot::channel::<()>();
        // The worker removes a partial export and the engine's directory.
        finish_before_exit(async {
            let _ = ended.await;
        });
        let mut worker = tokio::task::spawn_blocking(move || {
            let _running = running;
            duckdb::execute(analysis, worker_cancel, &worker_scanned)
        });
        let scan = Instant::now();
        let mut second = tokio::time::interval(Duration::from_secs(1));
        second.tick().await;
        let completed = loop {
            tokio::select! {
                result = &mut worker => break result.map_err(|_| DataError::Engine("worker"))??,
                _ = second.tick() => each_second(scan.elapsed()),
                _ = tokio::time::sleep_until(deadline) => { cancel.cancel(); let _ = worker.await; return Err(DataError::Timeout(scanned.context(start)).into()); }
                () = &mut stop => { cancel.cancel(); let _ = worker.await; return Err(DataError::Interrupted(scanned.context(start)).into()); }
            }
        };
        if let Some(clients) = &mut clients {
            tokio::select! {
                result = tokio::time::timeout_at(deadline, s3_data::verify_unchanged(clients, &files)) => result.map_err(|_| DataError::Timeout(scanned.context(start)))??,
                () = &mut stop => return Err(DataError::Interrupted(scanned.context(start)).into()),
            }
        }
        output.elapsed_ms = Some(start.elapsed().as_millis() as u64);
        // Either the run was measured or it was not: a request count without the
        // engine's own reads would be a number that looks complete and is not.
        if let (Some(clients), Some(transfer)) = (&clients, &completed.transfer) {
            output.meta.request_count = Some(clients.requests() + transfer.requests);
            output.meta.bytes_transferred = Some(transfer.bytes);
        }
        output.meta.sources = completed.sources;
        let incomplete = record_result(&mut output, completed.result);
        Ok(FinishedAnalysis {
            output,
            incomplete,
            export: completed.export,
        })
    }
}

/// Stops the statement of an analysis nobody waits for any more.
struct StopOnDrop(Arc<Cancellation>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Put the engine's result into the envelope with the advice it calls for,
/// and say whether it is partial: truncated, unless a preview stopped at the
/// rows it was asked for.
fn record_result(output: &mut DataOutput, payload: DataPayload) -> bool {
    let incomplete = payload.result.as_ref().is_some_and(|result| {
        result.truncated
            && !(output.operation == DataOperation::Preview
                && result.stop_reason.as_deref() == Some("max_rows"))
    });
    if let Some(result) = &payload.result {
        output.meta.returned_rows = Some(result.row_count);
        output.meta.returned_result_bytes = Some(result.result_bytes);
        if result.truncated {
            output.meta.next_actions.push(NextAction {
                kind: DataKind::Data, operation: DataOperation::Query,
                message: "Use --query with a narrower SELECT, raise the display limits, or use --query with --export for all rows; there is no continuation cursor.".into(),
            });
        }
    }
    if let Some(parquet) = &payload.parquet {
        output
            .meta
            .next_actions
            .extend(parquet_advice::projection_advice(parquet));
    }
    output.payload = Some(payload);
    incomplete
}

/// The region every bucket was read in, or each distinct one when the buckets
/// live in more than one region.
fn read_regions(regions: &BTreeMap<String, String>) -> Option<String> {
    let distinct: BTreeSet<&str> = regions.values().map(String::as_str).collect();
    (!distinct.is_empty()).then(|| distinct.into_iter().collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_reports_the_region_of_every_bucket_read() {
        let regions = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(bucket, region)| ((*bucket).to_owned(), (*region).to_owned()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(read_regions(&regions(&[])), None);
        assert_eq!(
            read_regions(&regions(&[("west", "us-west-2"), ("other", "us-west-2")])).as_deref(),
            Some("us-west-2")
        );
        assert_eq!(
            read_regions(&regions(&[
                ("west", "us-west-2"),
                ("tokyo", "ap-northeast-1")
            ]))
            .as_deref(),
            Some("ap-northeast-1, us-west-2")
        );
    }
}
