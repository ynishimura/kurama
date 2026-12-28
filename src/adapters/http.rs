//! `HttpClient` on reqwest: one client per process, a request timeout, no
//! redirects (a redirect would carry the `Authorization` header elsewhere).

use std::time::Duration;

use async_trait::async_trait;

use crate::adapters::output_file::OutputFile;
use crate::adapters::utils::error_chain::causes;
use crate::domain::types::limits;
use crate::ports::{HttpClient, HttpError, HttpRequest, HttpResponse};

pub struct ReqwestHttpClient {
    client: reqwest::Client,
    timeout: Duration,
}

impl ReqwestHttpClient {
    /// `accept_invalid_certs` is `kurama api -k`; never set it for OAuth
    /// token requests.
    pub fn new(timeout: Duration, accept_invalid_certs: bool) -> Result<Self, HttpError> {
        let builder = reqwest::Client::builder();
        Self::build(
            builder.danger_accept_invalid_certs(accept_invalid_certs),
            timeout,
        )
    }

    /// For a server on this computer: the proxy of the environment is another one,
    /// and would get what is sent.
    pub fn without_proxy(timeout: Duration) -> Result<Self, HttpError> {
        Self::build(reqwest::Client::builder().no_proxy(), timeout)
    }

    fn build(builder: reqwest::ClientBuilder, timeout: Duration) -> Result<Self, HttpError> {
        let client = builder
            .timeout(timeout)
            // reqwest adds this one to the clock without a look at its end.
            .read_timeout(timeout.min(Duration::from_secs(u32::MAX.into())))
            .redirect(reqwest::redirect::Policy::none())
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
        #[cfg(feature = "test-fakes")]
        let request = to_the_stand_in(request);
        let is_write = matches!(request.method.as_str(), "POST" | "PUT" | "PATCH");
        let is_empty = request.body.as_ref().is_none_or(Vec::is_empty);
        let mut builder = self.client.request(method, &request.url);
        // Else no length is sent, which some servers answer with a 411.
        if is_write && is_empty && request.header("content-length").is_none() {
            builder = builder.header("content-length", "0");
        }
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        if request.save_to.is_some() {
            // How long a file takes is no sign of trouble; a pause is, and the
            // read timeout ends it.
            builder = builder.timeout(Duration::MAX);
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
        let not_saved = |source| HttpError::NotSaved { status, source };
        let mut file = request
            .save_to
            .filter(|_| response.status().is_success())
            .map(OutputFile::create)
            .transpose()
            .map_err(not_saved)?;
        let limit = match (request.max_response_bytes, &file) {
            (Some(limit), _) => limit,
            (None, Some(_)) => u64::MAX,
            (None, None) => limits::HTTP.response_bytes,
        };
        let announced = response.content_length().unwrap_or_default();
        let mut length = 0;
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| classify(error, self.timeout))?
        {
            length += chunk.len() as u64;
            if announced.max(length) > limit {
                return Err(HttpError::TooLong { status, limit });
            }
            match &mut file {
                Some(file) => file.write(&chunk).map_err(not_saved)?,
                None => body.extend_from_slice(&chunk),
            }
        }
        if let Some(file) = file {
            file.keep().map_err(not_saved)?;
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// With `KURAMA_TEST_PROVIDER_ENDPOINT`, `https://<host>/<path>` goes to
/// `<endpoint>/<host>/<path>`, so that a scenario can use a shipped preset and
/// see which host a request was for.
#[cfg(feature = "test-fakes")]
fn to_the_stand_in(mut request: HttpRequest) -> HttpRequest {
    #[cfg(feature = "test-fakes")]
    let endpoint = std::env::var("KURAMA_TEST_PROVIDER_ENDPOINT");
    if let (Ok(endpoint), Some(rest)) = (endpoint, request.url.strip_prefix("https://")) {
        request.url = format!("{endpoint}/{rest}");
    }
    request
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

    /// Some servers answer a write that does not say its length with 411.
    #[tokio::test]
    async fn a_write_without_a_body_says_that_it_has_none() {
        let api = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200))
            .mount(&api)
            .await;
        let client = ReqwestHttpClient::new(Duration::from_secs(5), false).unwrap();
        let request = |method| HttpRequest::new(method, api.uri());
        for request in [
            request("POST"),
            request("PUT").with_body(vec![]),
            request("PATCH").with_header("Content-Length", "0"),
            request("POST").with_body(b"abc".to_vec()),
            request("GET"),
        ] {
            client.send(request).await.unwrap();
        }
        let received = api.received_requests().await.unwrap();
        let lengths = received.iter().map(|request| {
            let lengths = request.headers.get_all("content-length").iter();
            Vec::from_iter(lengths.map(|length| length.to_str().unwrap().to_owned()))
        });
        assert_eq!(
            Vec::from_iter(lengths),
            [vec!["0"], vec!["0"], vec!["0"], vec!["3"], vec![]]
        );
    }

    /// Answer one request with `answer`, then send nothing more and keep the
    /// connection, or end it where the answer says so.
    async fn answer_once(answer: String, ends: bool) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 4096]).await;
            for piece in answer.split_inclusive("abcd") {
                socket.write_all(piece.as_bytes()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            if !ends {
                std::future::pending::<()>().await;
            }
        });
        (url, server)
    }

    /// Neither a length that says so nor a body without one is read past the
    /// limit; at the limit it is whole.
    #[tokio::test]
    async fn a_response_is_read_up_to_the_limit() {
        // The longest `--timeout`: longer than the clock counts.
        let client = ReqwestHttpClient::new(Duration::from_secs(u64::MAX), false).unwrap();
        let chunks = "4\r\nabcd\r\n".repeat(3);
        let endless = format!("Transfer-Encoding: chunked\r\n\r\n{chunks}");
        let whole = format!("{endless}0\r\n\r\n");
        let long = "Content-Length: 1000000\r\n\r\nabcd".to_owned();
        for (answer, limit, length) in [
            (whole.clone(), 12, Some(12)),
            (whole, 11, None),
            (endless, 11, None),
            (long, 999_999, None),
        ] {
            let answer = format!("HTTP/1.1 201 Created\r\n{answer}");
            let (url, server) = answer_once(answer, false).await;
            let mut request = HttpRequest::new("GET", url);
            request.max_response_bytes = Some(limit);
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

    const LONG: &str = "Content-Length: 268435457\r\n\r\nabcd";

    /// The limit of a body kept in memory is not one of a file. Whatever ends
    /// the download early leaves the file as it was, and nothing beside it.
    #[tokio::test]
    async fn a_saved_response_is_whole_or_not_there() {
        let client = ReqwestHttpClient::new(Duration::from_secs(1), false).unwrap();
        // 15 pieces, 0.1 s apart: longer than the timeout, which is of a wait.
        let slow = format!("Content-Length: 60\r\n\r\n{}", "abcd".repeat(15));
        for (status, answer, limit, ends, expected) in [
            ("200 OK", slow.as_str(), None, true, Ok("")),
            (
                "200 OK",
                slow.as_str(),
                Some(59),
                true,
                Err("longer than the limit of 59"),
            ),
            ("200 OK", LONG, None, true, Err("end of file")),
            ("200 OK", LONG, None, false, Err("timed out after 1s")),
            (
                "500 Oops",
                LONG,
                None,
                true,
                Err("longer than the limit of 268435456"),
            ),
            (
                "404 Nope",
                "Content-Length: 4\r\n\r\nabcd",
                None,
                true,
                Ok("abcd"),
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("body");
            std::fs::write(&path, "as it was").unwrap();
            let (url, server) = answer_once(format!("HTTP/1.1 {status}\r\n{answer}"), ends).await;
            let mut request = HttpRequest::new("GET", url);
            request.max_response_bytes = limit;
            request.save_to = Some(path.clone());
            let sent = client.send(request).await;
            server.abort();
            match (&sent, expected) {
                (Ok(response), Ok(body)) => assert_eq!(response.body, body.as_bytes()),
                (Err(error), Err(part)) => assert!(error.to_string().contains(part), "{error}"),
                _ => panic!("{sent:?} for {status} {answer}"),
            }
            let saved = matches!(expected, Ok(""));
            let content = if saved {
                "abcd".repeat(15)
            } else {
                "as it was".into()
            };
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
            assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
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
