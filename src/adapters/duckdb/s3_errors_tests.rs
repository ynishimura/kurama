//! What a refused S3 read of the engine is called: its status decides, and
//! nothing the service wrote in the body.

use super::*;
use crate::domain::types::dataset::DataArgs;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

async fn read_object(status: u16, body: &str) -> String {
    let server = MockServer::start().await;
    let answer = ResponseTemplate::new(status).set_body_string(body);
    Mock::given(any()).respond_with(answer).mount(&server).await;
    let source: DataSource = serde_json::from_value(
        serde_json::json!({"name": "data", "path": "s3://bucket/rows.csv", "format": "csv"}),
    )
    .unwrap();
    let analysis = Analysis {
        files: vec![InputFile {
            source: source.name.clone(),
            uri: source.path.clone(),
            size: 10,
            etag: None,
            version_id: None,
            modified: None,
        }],
        sources: vec![source],
        limits: DataLimits::default(),
        request: DataRequest::Query(DataArgs {
            sql: Some("SELECT * FROM data".into()),
            ..Default::default()
        }),
        s3: Some(S3Access {
            credentials: Credentials::new("AKIA".into(), "secret".into(), None, None),
            regions: [("bucket".into(), "us-east-1".into())].into(),
            endpoint: Some(server.address().to_string()),
        }),
    };
    let run = move || execute(analysis, Arc::default(), &ScannedColumns::default());
    match tokio::task::spawn_blocking(run).await.unwrap() {
        Ok(_) => "read".into(),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn data_s3_a_refused_read_is_named_by_its_status_not_by_the_answer() {
    for (status, body, expected) in [
        (
            403,
            "HTTP 404 NoSuchKey",
            "S3 rejected the data operation (AccessDenied or expired credentials)",
        ),
        (
            404,
            "HTTP 403 AccessDenied",
            "S3 rejected the data operation (NoSuchKey)",
        ),
        (501, "HTTP 403 AccessDenied (404)", "S3 data request failed"),
    ] {
        assert_eq!(read_object(status, body).await, expected, "{status}");
    }
}
