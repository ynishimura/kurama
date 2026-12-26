//! Data CLI shorthand, S3 URL normalization and request validation tests.
use super::*;
#[test]
fn data_shorthand_accepts_paths_and_optional_table_names() {
    for input in [
        "events.jsonl",
        "./input",
        "/tmp/input",
        "s3://bucket/key.parquet",
    ] {
        let matches = command().try_get_matches_from(["data", input]).unwrap();
        let command = DataCommand::parse(&matches);
        let (request, url_region) = command.read_request().unwrap();
        assert!(command.workspace.is_none());
        assert_eq!(url_region, None);
        assert!(matches!(request, DataRequest::Preview(_)));
        assert_eq!(request.args().from, [input]);
    }
    for operation in ["--describe", "--preview", "--summary"] {
        let matches = command()
            .try_get_matches_from(["data", "lake", operation, "--json"])
            .unwrap();
        let command = DataCommand::parse(&matches);
        assert_eq!(command.workspace.as_deref(), Some("lake"));
        assert!(command.read_request().unwrap().0.args().table.is_none());
    }
}

fn parsed(words: &[&str]) -> DataCommand {
    let words = std::iter::once(&"data").chain(words);
    DataCommand::parse(&command().try_get_matches_from(words).unwrap())
}

/// A name alone is for a person: a caller that asked for JSON, or a run
/// without a terminal, has to say what it wants.
#[test]
fn data_opens_the_explorer_for_a_workspace_without_an_operation() {
    let bare = parsed(&["lake", "--max-rows", "5"]);
    assert!(bare.explore == Explore::OnTerminal);
    let (request, _) = bare.read_request().unwrap();
    assert!(matches!(request, DataRequest::Tables(_)));
    assert_eq!(request.args().max_rows, Some(5));

    assert!(parsed(&["./orders.csv", "--explore"]).explore == Explore::Asked);
    assert!(parsed(&["lake", "--explore"]).explore == Explore::Asked);
    for words in [
        vec!["./orders.csv"],
        vec!["lake", "--tables"],
        vec!["lake", "--query", "SELECT 1"],
    ] {
        assert!(parsed(&words).explore == Explore::No, "{words:?}");
    }
    for words in [vec!["lake", "--json"], vec!["lake", "--jq", "."]] {
        let command = parsed(&words);
        assert!(command.explore == Explore::No, "{words:?}");
        assert!(command.read_request().is_err(), "{words:?}");
    }
    for words in [
        vec!["data", "./a.csv", "--explore", "--json"],
        vec!["data", "./a.csv", "--explore", "--preview"],
        vec!["data", "./a.csv", "--explore", "--export", "out.csv"],
        vec!["data", "--request", "-", "--explore"],
    ] {
        assert!(command().try_get_matches_from(&words).is_err(), "{words:?}");
    }
}

/// The command the explorer copies reads what the explorer reads.
#[test]
fn data_input_words_parse_back_to_the_same_inputs() {
    for words in [
        vec!["lake"],
        vec!["./orders.csv"],
        vec!["--from", "orders"],
        vec!["./orders.csv", "shop.db"],
        vec!["--from", "orders", "--from=-shop.db"],
        vec!["--from=-orders.csv", "--date-format=-%d"],
        vec![
            "s3://bucket/events/*.csv",
            "--aws-profile",
            "dev",
            "--region",
            "us-west-2",
            "--type",
            "id=VARCHAR",
            "--delimiter",
            ";",
            "--comment",
            "",
            "--header",
            "false",
            "--date-format",
            "%d.%m.%Y",
            "--timestamp-format",
            "%s",
            "--memory-limit",
            "512MB",
            "--threads",
            "2",
            "--timeout",
            "9",
            "--max-rows",
            "7",
            "--max-result-bytes",
            "4096",
            "--max-temp-directory-size",
            "1GB",
            "--allow-spill",
            "true",
            "--max-source-objects",
            "3",
            "--max-source-bytes",
            "1000",
        ],
    ] {
        let mut asked = words.clone();
        asked.push("--tables");
        let command = parsed(&asked);
        let (request, _) = command.read_request().unwrap();
        let mut copied = input_words(command.workspace.as_deref(), request.args());
        assert_eq!(copied[..2], ["kurama", "data"]);
        copied.push("--tables".into());
        let copied: Vec<&str> = copied[2..].iter().map(String::as_str).collect();
        let again = parsed(&copied);
        assert_eq!(again.workspace, command.workspace, "{words:?}");
        // No `Debug`: the arguments hold SQL.
        assert!(
            again.read_request().unwrap().0.args() == request.args(),
            "{words:?}"
        );
    }
}

#[test]
fn data_https_normalization_removes_credentials_and_preserves_object_keys() {
    for (input, region) in [
        (
            "https://bucket.s3.amazonaws.com/a/../%E6%97%A5%E6%9C%AC%E8%AA%9E+%25//data.parquet?Signature=FAKE_SECRET#fragment",
            None,
        ),
        (
            "https://bucket.s3.ap-northeast-1.amazonaws.com/a/../%E6%97%A5%E6%9C%AC%E8%AA%9E+%25//data.parquet?X-Amz-Signature=FAKE_SECRET",
            Some("ap-northeast-1"),
        ),
        (
            "https://s3.us-west-2.amazonaws.com/bucket/a/../%E6%97%A5%E6%9C%AC%E8%AA%9E+%25//data.parquet?AWSAccessKeyId=FAKE_SECRET",
            Some("us-west-2"),
        ),
    ] {
        let matches = command()
            .try_get_matches_from(["data", "--from", input, "--preview", "data"])
            .unwrap();
        let (request, url_region) = DataCommand::parse(&matches).read_request().unwrap();
        assert_eq!(
            request.args().from,
            ["s3://bucket/a/../日本語+%//data.parquet"]
        );
        assert_eq!(url_region.as_deref(), region, "{input}");
        let with = |other| {
            parsed(&[input, other, "--tables"])
                .read_request()
                .unwrap()
                .1
        };
        assert_eq!(with("shop.db").as_deref(), region, "{input}");
        assert_eq!(with("s3://other/data.parquet"), None, "{input}");
    }
    for input in [
        "https://bucket.s3.amazonaws.com.evil.test/data.parquet?Signature=FAKE_SECRET",
        "https://user:FAKE_SECRET@bucket.s3.amazonaws.com/data.parquet",
        "https://bucket.s3.amazonaws.com:444/data.parquet?Signature=FAKE_SECRET",
        "https://bucket.s3.amazonaws.com/%2A.parquet?Signature=FAKE_SECRET",
        "https://bucket.s3.amazonaws.com/data.parquet?versionId=old&Signature=FAKE_SECRET",
        "https://bucket.s3.amazonaws.com?Signature=FAKE_SECRET/data.parquet",
        "https://bucket.s3.amazonaws.com#FAKE_SECRET/data.parquet",
    ] {
        let matches = command()
            .try_get_matches_from(["data", "--from", input, "--preview", "data"])
            .unwrap();
        let error = DataCommand::parse(&matches)
            .read_request()
            .err()
            .expect("URL must be rejected");
        assert!(!error.to_string().contains("FAKE_SECRET"));
    }
}

#[test]
fn data_request_conflicts_with_cli_operation_arguments() {
    assert!(
        command()
            .try_get_matches_from(["data", "--threads", "4294967296"])
            .is_err()
    );
    for tail in [
        ["--query", "SELECT 1"],
        ["--from", "a.csv"],
        ["--threads", "2"],
    ] {
        assert!(
            command()
                .try_get_matches_from(["data", "--request", "-"].into_iter().chain(tail))
                .is_err()
        );
    }
    assert!(
        command()
            .try_get_matches_from(["data", "lake", "--request", "-", "--json"])
            .is_ok()
    );
}
#[test]
fn data_request_rejects_unknown_keys_and_multiple_operations() {
    for text in [
        r#"{"operation":"query","args":{"sql":"SELECT 1","secret":"oops"}}"#,
        r#"{"operation":"query","args":{"sql":"SELECT 1"},"extra":1}"#,
    ] {
        assert!(serde_json::from_str::<DataRequest>(text).is_err());
    }
    assert!(
        command()
            .try_get_matches_from(["data", "--tables", "--query", "SELECT 1"])
            .is_err()
    );
}
