//! Resolve workspace and request precedence into one validated analysis plan.
use crate::{
    adapters::{aws::s3_data, config::Config, data_inputs::path_in},
    domain::functions::found_file::is_pattern,
    domain::types::dataset::{
        AD_HOC_TABLE, DataArgs, DataError, DataFormat, DataLimits, DataRequest, DataSource,
        InvalidInput, own_table_name,
    },
};
use std::{collections::BTreeSet, path::Path};

pub(crate) struct Plan {
    pub sources: Vec<DataSource>,
    pub limits: DataLimits,
    pub aws_profile: Option<String>,
    /// The region the request named, directly or through a regional S3 URL.
    /// Without one, S3 starts in the AWS profile's region and the bucket
    /// corrects it.
    pub region: Option<String>,
}

/// `workspace` is the `[data.*]` section that is read, unless the request
/// names an input.
pub(crate) fn plan(
    workspace: Option<&str>,
    request: &DataRequest,
    url_region: Option<String>,
    config: &Config,
) -> Result<Plan, DataError> {
    request.validate()?;
    let a = request.args();
    if workspace.is_some() != a.from.is_empty() {
        return Err(DataError::Invalid(InvalidInput::WorkspaceOrInput));
    }
    let (mut sources, mut limits, root, aws_profile, s3_source, region) =
        if let Some(name) = workspace {
            let w = config.data.get(name).ok_or_else(|| {
                DataError::Invalid(match Path::new(name).is_file() {
                    true => InvalidInput::unsupported_format(name),
                    false => InvalidInput::UnknownWorkspace,
                })
            })?;
            if has_csv_options(a) {
                return Err(DataError::Invalid(InvalidInput::WorkspaceCsvOptions));
            }
            (
                w.sources.clone(),
                w.limits.clone(),
                w.root_dir.clone(),
                if a.s3_source.is_some() {
                    None
                } else {
                    a.aws_profile.clone().or(w.aws_profile.clone())
                },
                if a.aws_profile.is_some() {
                    None
                } else {
                    a.s3_source.clone().or(w.s3_source.clone())
                },
                a.region.clone().or(w.region.clone()),
            )
        } else {
            (
                ad_hoc_sources(a)?,
                DataLimits::default(),
                None,
                a.aws_profile.clone(),
                a.s3_source.clone(),
                a.region.clone(),
            )
        };
    macro_rules! replace { ($($name:ident),*) => { $(if let Some(value) = &a.$name { limits.$name = value.clone(); })* }; }
    replace!(
        memory_limit,
        threads,
        max_rows,
        max_result_bytes,
        max_temp_directory_size,
        allow_spill,
        max_source_objects,
        max_source_bytes,
        query_timeout_secs
    );

    if matches!(request, DataRequest::Preview(_)) && a.max_rows.is_none() {
        limits.max_rows = limits.max_rows.min(100);
    }
    limits.validate()?;
    if aws_profile.is_some() && s3_source.is_some() {
        return Err(DataError::Invalid(InvalidInput::CredentialSourceConflict));
    }
    let (aws_profile, region) = if let Some(name) = s3_source {
        let source = config
            .s3
            .get(&name)
            .ok_or(DataError::Invalid(InvalidInput::UnknownS3Source))?;
        (
            Some(source.aws_profile.clone()),
            region.or(source.region.clone()),
        )
    } else {
        (aws_profile, region)
    };
    if region.as_ref().is_some_and(|r| r.trim().is_empty()) {
        return Err(InvalidInput::EmptyRegion.into());
    }
    let region = region.or(url_region);
    if aws_profile.as_ref().is_some_and(|p| p.trim().is_empty()) {
        return Err(InvalidInput::EmptyAwsProfile.into());
    }
    let root = match root {
        Some(root) => std::path::PathBuf::from(root),
        None => std::env::current_dir().map_err(DataError::Io)?,
    };
    for source in &mut sources {
        source.format = Some(source.inferred_format()?);
        let is_sqlite = source.format == Some(DataFormat::Sqlite);
        if source.path.starts_with("s3://") {
            if is_sqlite {
                return Err(InvalidInput::SqliteNotOneFile.into());
            }
            s3_data::split_uri(&source.path)?;
        } else {
            if source.path.contains("://") {
                return Err(DataError::Invalid(InvalidInput::UnsupportedSourceProtocol));
            }
            let path = path_in(&root, &source.path);
            if is_sqlite && is_pattern(&source.path) && !path.exists() {
                return Err(InvalidInput::SqliteNotOneFile.into());
            }
            source.path = path.to_string_lossy().into_owned();
        }
    }
    if let Some(path) = &a.export
        && (path.contains("://")
            || !Path::new(path)
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("parquet")
                }))
    {
        return Err(DataError::Invalid(InvalidInput::InvalidExportPath));
    }
    Ok(Plan {
        sources,
        limits,
        aws_profile,
        region,
    })
}

fn has_csv_options(a: &DataArgs) -> bool {
    !a.types.is_empty()
        || a.header.is_some()
        || a.delimiter.is_some()
        || a.comment.is_some()
        || a.date_format.is_some()
        || a.timestamp_format.is_some()
}

/// The files of the command line, each called what its file is.
fn ad_hoc_sources(a: &DataArgs) -> Result<Vec<DataSource>, DataError> {
    let mut names = BTreeSet::new();
    let formats = a.from.iter().map(|path| DataFormat::from_path(path));
    let csvs = formats.filter(|format| *format == Some(DataFormat::Csv));
    if csvs.count() > 1 && has_csv_options(a) {
        return Err(InvalidInput::SharedCsvOptions.into());
    }
    let source = |path: &String| {
        let format = DataFormat::from_path(path)
            .ok_or_else(|| DataError::Invalid(InvalidInput::unsupported_format(path)))?;
        let own = own_table_name(path).map(String::from);
        let (name, alias) = match own {
            Some(own) if a.from.len() > 1 || format == DataFormat::Sqlite => (own, None),
            own => (AD_HOC_TABLE.into(), own),
        };
        if !names.insert(name.to_lowercase()) {
            return Err(InvalidInput::InvalidSourceNames.into());
        }
        Ok(DataSource {
            name,
            alias,
            path: path.clone(),
            format: Some(format),
            types: a.types.clone(),
            header: a.header,
            delimiter: a.delimiter.clone(),
            comment: a.comment.clone(),
            date_format: a.date_format.clone(),
            timestamp_format: a.timestamp_format.clone(),
            union_by_name: false,
            hive_partitioning: false,
            skipped_lines: None,
            guessed_comment: None,
            guessed_date_format: None,
            guessed_timestamp_format: None,
            file_count: 0,
            mixed_columns: vec![],
            tables: vec![],
        })
    };
    a.from.iter().map(source).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config::parse(
            r#"
[s3.configured]
aws_profile = "workspace-profile"
region = "us-east-1"
[s3.override]
aws_profile = "override-profile"
region = "eu-west-1"
[data.lake]
s3_source = "configured"
[[data.lake.sources]]
name = "orders"
path = "s3://bucket/orders.csv"
"#,
        )
        .unwrap()
    }

    fn make_plan(args: &[&str], config: &Config) -> Result<Plan, DataError> {
        let matches = super::super::data_command::command()
            .try_get_matches_from(args)
            .unwrap();
        let command = super::super::data_command::DataCommand::parse(&matches);
        let (request, url_region) = command.read_request()?;
        plan(command.workspace.as_deref(), &request, url_region, config)
    }

    #[test]
    fn data_plan_credential_override_replaces_the_inherited_source() {
        let config = config();
        let plan = make_plan(
            &["data", "lake", "--tables", "--aws-profile", "explicit"],
            &config,
        )
        .unwrap();
        assert_eq!(plan.aws_profile.as_deref(), Some("explicit"));
        assert_eq!(plan.region, None);
        let mut config = config;
        let workspace = config.data.get_mut("lake").unwrap();
        workspace.s3_source = None;
        workspace.aws_profile = Some("direct-profile".into());
        let plan = make_plan(
            &["data", "lake", "--tables", "--s3-source", "override"],
            &config,
        )
        .unwrap();
        assert_eq!(plan.aws_profile.as_deref(), Some("override-profile"));
        assert_eq!(plan.region.as_deref(), Some("eu-west-1"));
    }

    #[test]
    fn data_plan_reads_the_region_of_a_regional_url_unless_one_is_named() {
        let url = "https://bucket.s3.us-west-2.amazonaws.com/orders.parquet";
        let plan = make_plan(&["data", "--from", url, "--preview"], &Config::default()).unwrap();
        assert_eq!(plan.region.as_deref(), Some("us-west-2"));
        let plan = make_plan(
            &["data", "--from", url, "--preview", "--region", "eu-west-1"],
            &Config::default(),
        )
        .unwrap();
        assert_eq!(plan.region.as_deref(), Some("eu-west-1"));
        let plan = make_plan(
            &[
                "data",
                "--from",
                "https://bucket.s3.amazonaws.com/orders.parquet",
                "--preview",
            ],
            &Config::default(),
        )
        .unwrap();
        assert_eq!(plan.region, None);
    }

    #[test]
    fn data_plan_requires_a_workspace_or_input() {
        assert!(matches!(
            make_plan(&["data", "--tables"], &Config::default()),
            Err(DataError::Invalid(InvalidInput::WorkspaceOrInput))
        ));
    }

    #[test]
    fn data_plan_calls_an_input_what_its_file_is_where_there_are_several() {
        let names = |args: &[&str]| {
            let args = [&["data"], args, &["--tables"]].concat();
            let plan = make_plan(&args, &config())?;
            let sources = plan.sources.into_iter();
            Ok::<_, DataError>(sources.map(|s| (s.name, s.alias)).collect::<Vec<_>>())
        };
        let name = |name: &str| (name.to_owned(), None);
        let alone = ("data".to_owned(), Some("a".to_owned()));
        assert_eq!(names(&["./a.csv"]).unwrap(), [alone]);
        assert_eq!(names(&["./a.csv", "b.db"]).unwrap(), [name("a"), name("b")]);
        assert_eq!(names(&["--from", "b.db"]).unwrap(), [name("b")]);
        // `temp` is a schema of DuckDB.
        let several = ["--from", "temp.db", "--from", "c.jsonl"];
        assert_eq!(names(&several).unwrap(), [name("data"), name("c")]);
        for args in [&["a.csv", "x/A.db"], &["1-*.csv", "2-*.csv"]] {
            assert!(matches!(
                names(args),
                Err(DataError::Invalid(InvalidInput::InvalidSourceNames))
            ));
        }
        for args in [&["lake", "b.db"], &["lake", "other"]] {
            assert!(matches!(
                names(args),
                Err(DataError::Invalid(InvalidInput::WorkspaceOrInput))
            ));
        }
        for input in ["shop-*.db", "s3://bucket/shop.db"] {
            assert!(matches!(
                names(&[input]),
                Err(DataError::Invalid(InvalidInput::SqliteNotOneFile))
            ));
        }
    }

    /// Each option is about how one file is written.
    #[test]
    fn data_plan_an_option_for_a_csv_is_for_one() {
        for (option, value) in [
            ("--type", "id=VARCHAR"),
            ("--header", "true"),
            ("--delimiter", "|"),
            ("--comment", ""),
            ("--date-format", "%Y"),
            ("--timestamp-format", "%Y"),
        ] {
            let plan = |inputs: &[&str]| {
                let args = [&["data"], inputs, &["--tables", option, value]].concat();
                make_plan(&args, &Config::default()).map(|_| ())
            };
            for inputs in [&["*.csv"][..], &["a.csv", "b.db", "c.jsonl"]] {
                assert!(plan(inputs).is_ok(), "{option} {inputs:?}");
            }
            assert!(matches!(
                plan(&["a.csv", "b.db", "c.csv.gz"]),
                Err(DataError::Invalid(InvalidInput::SharedCsvOptions))
            ));
        }
        assert!(make_plan(&["data", "a.csv", "b.csv", "--tables"], &Config::default()).is_ok());
    }

    #[test]
    fn data_plan_resolves_format_and_applies_request_limits() {
        let plan = make_plan(
            &[
                "data",
                "ORDERS.CSV",
                "--preview",
                "--timeout",
                "7",
                "--max-source-bytes",
                "123",
                "--max-rows",
                "42",
            ],
            &Config::default(),
        )
        .unwrap();
        assert!(matches!(
            plan.sources[0].format,
            Some(crate::domain::types::dataset::DataFormat::Csv)
        ));
        assert_eq!(plan.limits.query_timeout_secs, 7);
        assert_eq!(plan.limits.max_source_bytes, 123);
        assert_eq!(plan.limits.max_rows, 42);
        let plan = make_plan(&["data", "orders.csv", "--preview"], &Config::default()).unwrap();
        assert_eq!(plan.limits.max_rows, 100);
    }

    #[test]
    fn data_plan_options_a_workspace_does_not_take_are_rejected() {
        let config = config();
        for args in [
            vec!["data", "lake", "--tables", "--delimiter", "|"],
            vec!["data", "lake", "--tables", "--comment", ""],
            vec!["data", "lake", "--tables", "--s3-source", "missing"],
        ] {
            assert!(make_plan(&args, &config).is_err(), "{args:?}");
        }
    }
}
