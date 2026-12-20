//! Answer SDK requests in memory while exercising the real signer and decoder.

use aws_smithy_runtime_api::client::http::{
    HttpConnector, HttpConnectorFuture, SharedHttpClient, SharedHttpConnector, http_client_fn,
};
use aws_smithy_runtime_api::client::orchestrator::{HttpRequest, HttpResponse};
use aws_smithy_types::body::SdkBody;

struct Responder<F>(F);

impl<F> std::fmt::Debug for Responder<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Responder")
    }
}

impl<F, B> HttpConnector for Responder<F>
where
    F: Fn(http::Request<SdkBody>) -> http::Response<B> + Send + Sync,
    B: Into<SdkBody>,
{
    fn call(&self, request: HttpRequest) -> HttpConnectorFuture {
        let response = (self.0)(request.try_into_http1x().unwrap());
        let response = HttpResponse::try_from(response.map(Into::into)).unwrap();
        HttpConnectorFuture::new(async move { Ok(response) })
    }
}

pub(crate) fn mock_http_client<B: Into<SdkBody>>(
    respond: impl Fn(http::Request<SdkBody>) -> http::Response<B> + Send + Sync + 'static,
) -> SharedHttpClient {
    let connector = SharedHttpConnector::new(Responder(respond));
    http_client_fn(move |_, _| connector.clone())
}
