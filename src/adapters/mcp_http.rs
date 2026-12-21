//! `kurama mcp --listen`: the HTTP/1.1 listener (hyper), its deadlines and the bounded body read; what each request is answered with is `domain::functions::mcp_http`.
//!
//! Log the fixed endpoint and status. Other request targets are untrusted.

use std::convert::Infallible;
use std::future::Future;
use std::io::Result;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming as Body};
use hyper::header::{ALLOW, CONTENT_TYPE, WWW_AUTHENTICATE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::Value;
use tokio::net::TcpListener;

use crate::domain::functions::mcp::{Incoming, ToolRun, result};
use crate::domain::functions::mcp_access::Access;
use crate::domain::functions::mcp_http::{
    ENDPOINT, McpToken, Refusal, RequestHead, admit, read_body,
};
use crate::domain::types::limits::McpHttpLimits;

/// Runs the command of one call of the named tool and answers its MCP tool
/// result.
pub type RunTool = Arc<
    dyn Fn(String, ToolRun, Arc<Access>) -> Pin<Box<dyn Future<Output = Value> + Send>>
        + Send
        + Sync,
>;

/// Bound at startup. No tool argument or session header selects a scope.
pub struct HttpClient {
    pub name: Option<String>,
    pub token: McpToken,
    pub exposed: Vec<String>,
    /// The sections the tools may name.
    pub access: Arc<Access>,
}

/// One authenticated dispatch decision, separate from a child command's outcome.
pub type RecordDecision = Arc<dyn Fn(&str, &str, bool) + Send + Sync>;

pub struct Endpoint {
    pub record_decision: RecordDecision,
    pub clients: Vec<HttpClient>,
    pub run_tool: RunTool,
    /// `limits::MCP_HTTP`; a test passes shorter deadlines.
    pub limits: McpHttpLimits,
}

/// Bind `address`; the port is the one asked for, or the one the system
/// picked for port 0.
pub async fn bind(address: SocketAddr) -> Result<(TcpListener, SocketAddr)> {
    let listener = TcpListener::bind(address).await?;
    let local = listener.local_addr()?;
    Ok((listener, local))
}

/// Answer connections until the process ends. A connection that cannot be
/// accepted (the descriptors are used up, the client reset it first) is that
/// connection's failure, never the server's: anyone who can reach the port
/// could otherwise stop it.
pub async fn serve(listener: TcpListener, endpoint: Arc<Endpoint>) {
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                crate::console::write_line(&format!("accept failed: {error}"));
                // Descriptors used up stay used up for a while: do not spin.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let endpoint = Arc::clone(&endpoint);
        let header_secs = endpoint.limits.header_secs;
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let endpoint = Arc::clone(&endpoint);
                async move { Ok::<_, Infallible>(answer(request, &endpoint).await) }
            });
            // A client that stops sending its headers is dropped; a broken
            // connection is the client's business, not the server's.
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(header_secs))
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

async fn answer(request: Request<Body>, endpoint: &Endpoint) -> Response<Full<Bytes>> {
    let operation = match (request.method().as_str(), request.uri().path()) {
        ("POST", ENDPOINT) => "POST /mcp",
        _ => "other request",
    };
    let (response, name) = match admit_client(&request, &endpoint.clients) {
        Ok(client) => {
            let response = exchange(request, endpoint, client)
                .await
                .unwrap_or_else(|refusal| refused(&refusal));
            (response, client.name.as_deref())
        }
        Err(refusal) => (refused(&refusal), None),
    };
    let label = name
        .map(|name| format!(" client={name}"))
        .unwrap_or_default();
    crate::console::write_line(&format!(
        "{operation} {}{label}",
        response.status().as_u16()
    ));
    response
}

fn admit_client<'a>(
    request: &Request<Body>,
    clients: &'a [HttpClient],
) -> std::result::Result<&'a HttpClient, Refusal> {
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let head = RequestHead {
        method: request.method().as_str(),
        // This is an origin server. Absolute-form targets may name a
        // second authority, so they never select the endpoint.
        path: if request.uri().authority().is_none() {
            request.uri().path()
        } else {
            ""
        },
        headers: &headers,
    };
    for client in clients {
        match admit(&head, &client.token) {
            Err(Refusal::Unauthorized) => continue,
            Err(refusal) => return Err(refusal),
            Ok(()) => return Ok(client),
        }
    }
    Err(Refusal::Unauthorized)
}

async fn exchange(
    request: Request<Body>,
    endpoint: &Endpoint,
    client: &HttpClient,
) -> std::result::Result<Response<Full<Bytes>>, Refusal> {
    let version = request
        .headers()
        .get("mcp-protocol-version")
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    let body = tokio::time::timeout(
        Duration::from_secs(endpoint.limits.body_secs),
        Limited::new(request.into_body(), endpoint.limits.body_bytes).collect(),
    )
    .await
    .map_err(|_| Refusal::BadRequest(None))?
    .map_err(
        |error| match error.downcast_ref::<http_body_util::LengthLimitError>() {
            Some(_) => Refusal::PayloadTooLarge,
            None => Refusal::BadRequest(None),
        },
    )?
    .to_bytes();
    let record = |tool: &str, allowed| {
        if let Some(name) = &client.name {
            (endpoint.record_decision)(name, tool, allowed);
        }
    };
    Ok(
        match read_body(&body, version.as_deref(), &client.exposed, &client.access)? {
            Incoming::Nothing => empty(StatusCode::ACCEPTED),
            Incoming::Answer(answer) => json(StatusCode::OK, &answer),
            Incoming::Refused { tool, answer } => {
                record(tool, false);
                json(StatusCode::OK, &answer)
            }
            Incoming::Call { id, tool, run } => {
                record(&tool, true);
                let answer = (endpoint.run_tool)(tool, run, Arc::clone(&client.access)).await;
                json(StatusCode::OK, &result(id, answer))
            }
        },
    )
}

fn refused(refusal: &Refusal) -> Response<Full<Bytes>> {
    let status = StatusCode::from_u16(refusal.status()).expect("a refusal is an HTTP status");
    match refusal {
        Refusal::Unauthorized => {
            let mut response = empty(status);
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, "Bearer".parse().expect("a header value"));
            response
        }
        Refusal::MethodNotAllowed => {
            let mut response = empty(status);
            response
                .headers_mut()
                .insert(ALLOW, "POST".parse().expect("a header value"));
            response
        }
        Refusal::BadRequest(Some(error)) => json(status, error),
        _ => empty(status),
    }
}

fn empty(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = status;
    response
}

fn json(status: StatusCode, value: &Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(value.to_string())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        "application/json".parse().expect("a header value"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    /// A server with one-second deadlines, answering every tool call `{}`.
    async fn server() -> SocketAddr {
        let (listener, address) = bind("127.0.0.1:0".parse().unwrap()).await.unwrap();
        let run_tool: RunTool = Arc::new(|_, _, _| Box::pin(async { serde_json::json!({}) }));
        let endpoint = Endpoint {
            record_decision: Arc::new(|_, _, _| {}),
            clients: vec![HttpClient {
                name: None,
                token: McpToken::new("t0ken".into()).unwrap(),
                exposed: Vec::new(),
                access: Arc::new(Access::open()),
            }],
            run_tool,
            limits: McpHttpLimits {
                body_bytes: 1024,
                header_secs: 1,
                body_secs: 1,
            },
        };
        tokio::spawn(serve(listener, Arc::new(endpoint)));
        address
    }

    /// Write `bytes`, then read until the server closes, and how long it took.
    async fn exchange(address: SocketAddr, bytes: &[u8]) -> (String, Duration) {
        let started = Instant::now();
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream.write_all(bytes).await.unwrap();
        let mut answer = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut answer)).await;
        (
            String::from_utf8_lossy(&answer).into_owned(),
            started.elapsed(),
        )
    }

    #[tokio::test]
    async fn a_body_that_stops_arriving_is_400_at_the_body_deadline() {
        let address = server().await;
        let (answer, took) = exchange(
            address,
            b"POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer t0ken\r\n\
              Content-Type: application/json\r\nContent-Length: 10\r\n\r\n{\"a\"",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer:?}");
        assert!(
            took >= Duration::from_millis(900) && took < Duration::from_secs(4),
            "{took:?}"
        );
    }

    #[tokio::test]
    async fn headers_that_never_end_close_the_connection_at_the_header_deadline() {
        let address = server().await;
        let (_, took) = exchange(address, b"POST /mcp HTTP/1.1\r\nHost: x\r\n").await;
        assert!(
            took >= Duration::from_millis(900) && took < Duration::from_secs(4),
            "{took:?}"
        );
    }

    #[tokio::test]
    async fn a_method_other_than_post_says_which_one_is_allowed() {
        let address = server().await;
        let (answer, _) = exchange(
            address,
            b"GET /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: t0ken\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 405"), "{answer:?}");
        assert!(
            answer.to_ascii_lowercase().contains("\r\nallow: post\r\n"),
            "{answer:?}"
        );
    }
}
