//! Check the published data contract against its typed parser and output.
use super::*;
use crate::domain::types::dataset::{DataArgs, DataKind, DataMeta, DataSource};

#[test]
fn data_capabilities_advertise_only_accepted_request_operations() {
    let doc = capabilities();
    for source in ["local", "s3"] {
        assert_eq!(doc["capabilities"][source], cfg!(feature = "analytics"));
    }
    for operation in doc["request_operations"].as_array().unwrap() {
        let args = if operation == "query" {
            json!({"sql":"SELECT 1"})
        } else {
            json!({})
        };
        let request: DataRequest =
            serde_json::from_value(json!({"operation":operation,"args":args})).unwrap();
        assert!(request.validate().is_ok(), "{operation}");
    }
    let schema_operations: Vec<_> = doc["request_schema"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| variant["properties"]["operation"]["const"].clone())
        .collect();
    assert_eq!(doc["request_operations"], json!(schema_operations));
    assert!(
        !doc["request_operations"]
            .as_array()
            .unwrap()
            .contains(&json!("export"))
    );
    assert!(
        doc["result_operations"]
            .as_array()
            .unwrap()
            .contains(&json!("export"))
    );
    assert!(
        doc["operation_modifiers"]["export"]
            .as_str()
            .unwrap()
            .contains("args.export")
    );
    let args = serde_json::to_value(schemars::schema_for!(DataArgs)).unwrap();
    for key in doc["defaults"].as_object().unwrap().keys() {
        assert!(!args["properties"][key].is_null(), "unusable default {key}");
    }
}

#[test]
fn data_result_schema_comes_from_the_same_type_as_the_output() {
    assert_eq!(
        result_schema(),
        serde_json::to_value(schemars::schema_for!(DataOutput)).unwrap()
    );
    let output = DataOutput {
        schema_version: 1,
        kind: DataKind::Data,
        operation: DataOperation::Tables,
        target: "ad-hoc".into(),
        meta: DataMeta::planned(vec![], DataLimits::default(), None, None),
        dry_run: Some(true),
        payload: None,
        elapsed_ms: None,
    };
    let value = serde_json::to_value(output).unwrap();
    for key in result_schema()["required"].as_array().unwrap() {
        assert!(
            value.get(key.as_str().unwrap()).is_some(),
            "missing required key {key}"
        );
    }
    assert!(value.get("engine").is_none());
    assert!(value["meta"].get("inputs").is_none());
    assert_eq!(value["operation"], "tables");
}

/// The two fields of a source that are an answer and no option.
#[test]
fn data_what_is_not_read_is_in_the_result_schema_and_not_in_a_configuration() {
    for answer in ["skipped_lines", "comment"] {
        let written = json!({"name": "a", "path": "a.csv", answer: null});
        let refused = serde_json::from_value::<DataSource>(written).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains(&format!("unknown field `{answer}`"))
        );
    }

    let configured = json!({"name": "a", "path": "a.csv"});
    let mut source: DataSource = serde_json::from_value(configured).unwrap();
    let properties = &result_schema()["$defs"]["DataSource"]["properties"];
    let value = serde_json::to_value(&source).unwrap();
    assert!(value.get("skipped_lines").is_none() && value.get("comment").is_none());
    (source.skipped_lines, source.file_count) = (Some(2), 12);
    source.comment = Some("#".into());
    for key in serde_json::to_value(&source)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
    {
        assert!(properties.get(key).is_some(), "{key} is not in the schema");
    }

    let mut other = source.clone();
    (other.name, other.skipped_lines, other.file_count) = ("b".into(), Some(1), 1);
    let mut third = source.clone();
    (third.name, third.skipped_lines, third.file_count) = ("c".into(), None, 1);
    let limits = DataLimits::default;
    let whole = DataMeta::planned(vec![], limits(), None, None);
    assert_eq!(
        (whole.lines_not_read(), whole.comments_not_read()),
        (None, None)
    );
    let commented = DataMeta::planned(vec![third], limits(), None, None);
    assert_eq!(commented.lines_not_read(), None);
    assert_eq!(
        commented.comments_not_read().as_deref(),
        Some(
            "\"#\" begins a comment in c: lines that start with it are not read, and values end before it"
        )
    );
    other.comment = None;
    let short = DataMeta::planned(vec![source, other], limits(), None, None);
    assert_eq!(
        short.comments_not_read().as_deref(),
        Some(
            "\"#\" begins a comment in the first of 12 files of a, and perhaps in the others: lines that start with it are not read, and values end before it"
        )
    );
    assert_eq!(
        short.lines_not_read().as_deref(),
        Some(
            "2 leading lines of the first of 12 files of a not read, and the others may lose lines too; 1 leading line of b not read"
        )
    );
}
