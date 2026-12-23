//! The two signed reads of an authorized Step Functions diagnosis. Credentials and raw replies stay here.

use std::time::Duration;

use crate::adapters::sigv4::sign_request;
use crate::domain::functions::signing_target::SigningTarget;
use crate::domain::functions::step_functions::{
    Authorized, Diagnostic, EVENT_LIMIT, ReadFailed, classify_refusal,
};
use crate::domain::types::{Credentials, HttpRequest};
use serde::de::DeserializeOwned;
use serde_json::json;

/// One attempt per operation, one history page, no redirects, no endpoint overrides.
pub async fn read_failure<'a>(
    request: &Authorized<'a>,
    credentials: &Credentials,
) -> Result<Diagnostic<'a>, ReadFailed> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| ReadFailed::Unverified)?;
    let target = SigningTarget {
        service: "states".into(),
        region: request.region().into(),
    };
    let description = read(
        &client,
        credentials,
        &target,
        "DescribeExecution",
        json!({"executionArn": request.arn(), "includedData": "METADATA_ONLY"}),
    )
    .await?;
    request.check_description(description)?;
    let history = read(
        &client,
        credentials,
        &target,
        "GetExecutionHistory",
        json!({"executionArn": request.arn(), "includeExecutionData": false,
               "maxResults": EVENT_LIMIT, "reverseOrder": true}),
    )
    .await?;
    request.diagnose(history)
}

async fn read<T: DeserializeOwned>(
    client: &reqwest::Client,
    credentials: &Credentials,
    target: &SigningTarget,
    operation: &'static str,
    body: serde_json::Value,
) -> Result<T, ReadFailed> {
    let url = format!("https://states.{}.amazonaws.com/", target.region);
    #[cfg(feature = "test-fakes")]
    let url = std::env::var("KURAMA_TEST_STATES_ENDPOINT").unwrap_or(url);
    let request = HttpRequest::new("POST", url)
        .with_header("content-type", "application/x-amz-json-1.0")
        .with_header("x-amz-target", format!("AWSStepFunctions.{operation}"))
        .with_body(body.to_string().into_bytes());
    let signed = sign_request(request, credentials, target, crate::adapters::clock::now())
        .map_err(|_| ReadFailed::Unverified)?;
    let mut post = client
        .post(signed.url)
        .body(signed.body.ok_or(ReadFailed::Unverified)?);
    for (key, value) in signed.headers {
        post = post.header(key, value);
    }
    let mut reply = post.send().await.map_err(|_| ReadFailed::Unverified)?;
    let status = reply.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|_| ReadFailed::Unverified)? {
        if bytes.len() + chunk.len() > 1024 * 1024 {
            return Err(ReadFailed::Unverified);
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        return Err(classify_refusal(status.as_u16(), &bytes));
    }
    serde_json::from_slice(&bytes).map_err(|_| ReadFailed::Unverified)
}
