//! HTTP client port: sends one request, returns the response. The OAuth
//! token flows and `kurama api` both go through it, so one fake serves every
//! scenario and one mock every unit test.

use async_trait::async_trait;

pub use crate::domain::types::http::{HttpRequest, HttpResponse};

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("request timed out after {seconds}s")]
    Timeout { seconds: u64 },
    #[error("could not connect: {0}")]
    Connect(String),
    /// None of the body is used: its beginning would look like all of it.
    #[error("the response (HTTP {status}) is longer than the limit of {limit} bytes")]
    TooLong { status: u16, limit: u64 },
    /// The file of `save_to`; whatever was there is left as it was.
    #[error("cannot write the response body: {source}")]
    NotSaved { status: u16, source: std::io::Error },
    #[error("{0}")]
    Other(String),
}

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait HttpClient: Send + Sync {
    /// Send the request and return whatever status comes back; only
    /// transport failures are errors.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError>;
}
