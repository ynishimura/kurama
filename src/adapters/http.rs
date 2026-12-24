//! `HttpClient` on reqwest: one client per process, a request timeout, no
//! redirects (a redirect would carry the `Authorization` header elsewhere).

use std::time::Duration;

use async_trait::async_trait;

use crate::adapters::utils::error_chain::causes;
use crate::ports::{HttpClient, HttpError, HttpRequest, HttpResponse};

pub struct ReqwestHttpClient {
    client: reqwest::Client,
    timeout: Duration,
}

impl ReqwestHttpClient {
    /// `accept_invalid_certs` is `kurama api -k`; never set it for OAuth
    /// token requests.
    pub fn new(timeout: Duration, accept_invalid_certs: bool) -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .danger_accept_invalid_certs(accept_invalid_certs)
            .user_agent(concat!("kurama/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| HttpError::Other(format!("HTTP client: {error}")))?;
        Ok(Self { client, timeout })
    }
}

#[async_trait]
impl HttpClient for ReqwestHttpClient {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::Other(format!("invalid HTTP method {:?}", request.method)))?;
        let mut builder = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let mut response = builder
            .send()
            .await
            .map_err(|error| classify(error, self.timeout))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        let limit = request.max_response_bytes;
        let too_long = HttpError::TooLong { status, limit };
        if response
            .content_length()
            .is_some_and(|length| length > limit)
        {
            return Err(too_long);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| classify(error, self.timeout))?
        {
            body.extend_from_slice(&chunk);
            if body.len() as u64 > limit {
                return Err(too_long);
            }
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// The request URL can contain credentials in any component.
fn classify(error: reqwest::Error, timeout: Duration) -> HttpError {
    let error = error.without_url();
    if error.is_timeout() {
        return HttpError::Timeout {
            seconds: timeout.as_secs(),
        };
    }
    let message = causes(&error);
    if error.is_connect() {
        HttpError::Connect(message)
    } else {
        HttpError::Other(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A redirect to another origin comes back as the 302 itself: following
    /// it would send the API's `Authorization` to a host it was not meant
    /// for.
    #[tokio::test]
    async fn a_redirect_is_returned_and_never_followed() {
        let elsewhere = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200))
            .mount(&elsewhere)
            .await;
        let api = MockServer::start().await;
        let location = format!("{}/stolen", elsewhere.uri());
        Mock::given(any())
            .respond_with(ResponseTemplate::new(302).insert_header("Location", location.as_str()))
            .mount(&api)
            .await;

        let client = ReqwestHttpClient::new(Duration::from_secs(5), false).unwrap();
        let response = client
            .send(
                HttpRequest::new("GET", format!("{}/user", api.uri()))
                    .with_header("Authorization", "Bearer api-token"),
            )
            .await
            .unwrap();

        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some(location.as_str()));
        let received = api.received_requests().await.unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(
            received[0].headers.get("authorization").unwrap(),
            "Bearer api-token"
        );
        assert!(
            elsewhere.received_requests().await.unwrap().is_empty(),
            "the redirect target was called"
        );
    }

    /// Neither a length that says so nor a body without one is read past the
    /// limit; at the limit it is whole.
    #[tokio::test]
    async fn a_response_is_read_up_to_the_limit() {
        let client = ReqwestHttpClient::new(Duration::from_secs(5), false).unwrap();
        let chunks = "4\r\nabcd\r\n".repeat(3);
        let endless = format!("Transfer-Encoding: chunked\r\n\r\n{chunks}");
        let whole = format!("{endless}0\r\n\r\n");
        let long = "Content-Length: 1000000\r\n\r\n".to_owned();
        for (answer, limit, length) in [
            (whole.clone(), 12, Some(12)),
            (whole, 11, None),
            (endless, 11, None),
            (long, 999_999, None),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let (mut socket, _) = listener.accept().await.unwrap();
                let _ = socket.read(&mut [0; 4096]).await;
                let answer = format!("HTTP/1.1 201 Created\r\n{answer}");
                socket.write_all(answer.as_bytes()).await.unwrap();
                // Never more, and never the end.
                std::future::pending::<()>().await;
            });
            let mut request = HttpRequest::new("GET", url);
            request.max_response_bytes = limit;
            let sent = client.send(request).await;
            server.abort();
            match (sent, length) {
                (Ok(response), Some(length)) => assert_eq!(response.body.len(), length),
                (
                    Err(HttpError::TooLong {
                        status: 201,
                        limit: named,
                    }),
                    None,
                ) => {
                    assert_eq!(named, limit);
                }
                (sent, _) => panic!("{sent:?} at {limit}"),
            }
        }
    }

    /// reqwest names the URL in its error, and a `query` source's credential
    /// is part of the URL: the message must not carry it.
    #[tokio::test]
    async fn a_failed_request_omits_the_url() {
        let client = ReqwestHttpClient::new(Duration::from_secs(5), false).unwrap();
        // Port 1 on loopback: refused at once, no server involved.
        let error = client
            .send(HttpRequest::new(
                "GET",
                "http://127.0.0.1:1/api/v2/users/myself?apiKey=s3cret-key",
            ))
            .await
            .unwrap_err();

        let message = error.to_string();
        assert!(matches!(error, HttpError::Connect(_)), "{message}");
        assert!(!message.contains("s3cret-key"), "{message}");
        assert!(
            !message.contains("myself") && !message.contains("127.0.0.1"),
            "{message}"
        );
    }
}
