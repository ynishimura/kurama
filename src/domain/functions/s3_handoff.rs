//! The `kurama data` operation an S3 object can be opened with: the exact `from` URI, the `[s3.*]` or AWS profile that signs it, and what was observed of the object as provenance; derived once for `kurama s3 --json` and the S3 explorer.
use super::found_file::is_pattern;
use super::operation_command::shell_quote;
use crate::domain::types::dataset::DataFormat;
use crate::domain::types::s3_browse::S3Source;
use crate::domain::types::s3_object::{DataHandoffArgs, S3NextAction, S3Provenance};

/// What was observed of one object.
pub struct Observed<'a> {
    pub bucket: &'a str,
    pub key: &'a str,
    pub etag: Option<&'a str>,
    pub size: u64,
    pub last_modified: Option<&'a str>,
}

/// The region a `kurama data` that repeats a read has to be told: it reads in
/// `--region` or the `[s3.*]`'s own, and follows the bucket only without either.
pub fn region_to_name<'a>(
    given: bool,
    source_region: Option<&str>,
    read_in: &'a str,
) -> Option<&'a str> {
    let elsewhere = source_region.is_some_and(|region| region != read_in);
    (given || elsewhere).then_some(read_in)
}

/// The `kurama data --describe` of an object whose name is a format `data`
/// reads in S3 (CSV, JSONL, Parquet, gzip included); `None` for any other, and for
/// one that `data` would take for a pattern.
pub fn data_handoff(
    source: &S3Source,
    region: Option<&str>,
    object: &Observed<'_>,
) -> Option<S3NextAction> {
    DataFormat::from_path(object.key)
        .filter(|format| *format != DataFormat::Sqlite && !is_pattern(object.key))?;
    let args = DataHandoffArgs {
        from: [format!("s3://{}/{}", object.bucket, object.key)],
        source: source.clone(),
        region: region.map(str::to_owned),
    };
    Some(S3NextAction {
        kind: "data",
        operation: "describe",
        message: format!(
            "describe its columns with `{}`; data reads the object again",
            command_line(&args)
        ),
        args,
        provenance: S3Provenance {
            etag: object.etag.map(str::to_owned),
            size: object.size,
            last_modified: object.last_modified.map(str::to_owned),
        },
    })
}

/// The command line that runs a next action, each argument one shell word.
pub fn handoff_command(action: &S3NextAction) -> String {
    command_line(&action.args)
}

fn command_line(args: &DataHandoffArgs) -> String {
    let (flag, name) = match &args.source {
        S3Source::Section(name) => ("--s3-source", name),
        S3Source::Profile(name) => ("--aws-profile", name),
    };
    let region = args
        .region
        .as_ref()
        .map(|region| format!(" --region {}", shell_quote(region)))
        .unwrap_or_default();
    format!(
        "kurama data --from {} {flag} {}{region} --describe",
        shell_quote(&args.from[0]),
        shell_quote(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observed(key: &str) -> Observed<'_> {
        Observed {
            bucket: "lake",
            key,
            etag: Some("\"e1\""),
            size: 42,
            last_modified: Some("2026-09-01T00:00:00Z"),
        }
    }

    #[test]
    fn s3_handoff_names_the_region_data_would_not_find_itself() {
        // Nothing was given and the source names none, or this one: `data`
        // follows the bucket.
        assert_eq!(region_to_name(false, None, "us-west-2"), None);
        assert_eq!(region_to_name(false, Some("us-west-2"), "us-west-2"), None);
        assert_eq!(
            region_to_name(false, Some("us-east-1"), "us-west-2"),
            Some("us-west-2")
        );
        assert_eq!(region_to_name(true, None, "us-west-2"), Some("us-west-2"));
    }

    #[test]
    fn s3_handoff_names_the_exact_uri_the_source_and_what_was_seen() {
        let assets = S3Source::Section("assets".into());
        let action = data_handoff(&assets, None, &observed("a b/'x'.PARQUET")).unwrap();
        assert_eq!((action.kind, action.operation), ("data", "describe"));
        assert_eq!(action.args.from, ["s3://lake/a b/'x'.PARQUET"]);
        assert_eq!(
            serde_json::to_value(&action.args).unwrap(),
            serde_json::json!({"from": ["s3://lake/a b/'x'.PARQUET"], "s3_source": "assets"})
        );
        assert_eq!(
            action.provenance,
            S3Provenance {
                etag: Some("\"e1\"".into()),
                size: 42,
                last_modified: Some("2026-09-01T00:00:00Z".into()),
            }
        );
        assert_eq!(
            handoff_command(&action),
            "kurama data --from 's3://lake/a b/'\\''x'\\''.PARQUET' --s3-source assets --describe"
        );
        assert!(action.message.contains(&handoff_command(&action)));
    }

    #[test]
    fn s3_handoff_names_the_profile_when_no_section_signs() {
        let dev = S3Source::Profile("dev".into());
        let action = data_handoff(&dev, None, &observed("r.csv")).unwrap();
        assert_eq!(
            serde_json::to_value(&action.args).unwrap(),
            serde_json::json!({"from": ["s3://lake/r.csv"], "aws_profile": "dev"})
        );
        assert_eq!(
            handoff_command(&action),
            "kurama data --from s3://lake/r.csv --aws-profile dev --describe"
        );
        // A region given to this run is one the profile may not have.
        let action = data_handoff(&dev, Some("eu-west-1"), &observed("r.csv")).unwrap();
        assert_eq!(
            serde_json::to_value(&action.args).unwrap(),
            serde_json::json!({"from": ["s3://lake/r.csv"], "aws_profile": "dev", "region": "eu-west-1"})
        );
        assert_eq!(
            handoff_command(&action),
            "kurama data --from s3://lake/r.csv --aws-profile dev --region eu-west-1 --describe"
        );
    }

    #[test]
    fn s3_handoff_names_a_region_the_source_does_not_give() {
        for (given, source_region, expected) in [
            (true, Some("us-east-1"), Some("us-east-1")),
            (true, None, Some("us-east-1")),
            (false, Some("us-east-1"), None),
            (false, Some("eu-west-1"), Some("us-east-1")),
            // `data` follows the bucket to its region on its own.
            (false, None, None),
        ] {
            let named = region_to_name(given, source_region, "us-east-1");
            assert_eq!(named, expected, "{given} {source_region:?}");
        }
    }

    #[test]
    fn s3_handoff_offers_only_what_data_reads() {
        let source = S3Source::Section("s".into());
        for key in ["r.csv", "r.csv.gz", "e.jsonl", "e.ndjson.gz", "t.parquet"] {
            assert!(
                data_handoff(&source, None, &observed(key)).is_some(),
                "{key}"
            );
        }
        for key in [
            "r.json",
            "notes.txt",
            "image.png",
            "dir/",
            "parquet",
            "r[1].csv",
            "app.db",
        ] {
            assert!(
                data_handoff(&source, None, &observed(key)).is_none(),
                "{key}"
            );
        }
    }
}
