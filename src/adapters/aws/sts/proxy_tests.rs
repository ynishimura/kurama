use super::*;
use crate::adapters::aws::sts::service::{Signing, StsService};
use crate::domain::types::SigningKeys;
use crate::ports::sts::{
    AssumeRoleRequest, GetSessionTokenRequest, SourceCredentials, StsError, StsOperations,
};
use aws_config::timeout::TimeoutConfig;
use aws_config::{BehaviorVersion, Region, SdkConfig};
use aws_credential_types::Credentials;
use aws_credential_types::provider::SharedCredentialsProvider;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// What a fake proxy saw: the request line an HTTP proxy got, the address a
/// SOCKS5 one was asked to connect to, and what came through the tunnel.
type Asked = Arc<Mutex<Vec<String>>>;

/// An endpoint no resolver knows: only a proxy can reach it.
const ENDPOINT: &str = "http://sts.kurama.test:8080";

/// The same endpoint over TLS, as STS itself is.
const TLS_ENDPOINT: &str = "https://sts.kurama.test";

fn config(endpoint: &str) -> SdkConfig {
    SdkConfig::builder()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("us-east-1"))
        .credentials_provider(SharedCredentialsProvider::new(Credentials::new(
            "AKIASOURCE",
            "source-secret",
            None,
            None,
            "test",
        )))
        .endpoint_url(endpoint)
        .retry_config(aws_config::retry::RetryConfig::disabled())
        .build()
}

fn service(endpoint: &str, proxy: &str) -> StsService {
    service_of(&config(endpoint), proxy)
}

fn service_of(config: &SdkConfig, proxy: &str) -> StsService {
    StsService::from_sdk_config(
        config,
        Signing {
            profile: "dev".into(),
            keys: SigningKeys::Sdk,
        },
        Some(StsProxy::parse(proxy).unwrap()),
    )
}

/// The answer to an STS request, built from the action the request named.
fn answer(request: &str) -> String {
    let action = if request.contains("Action=AssumeRole") {
        "AssumeRole"
    } else {
        "GetSessionToken"
    };
    let body = format!(
        "<{action}Response xmlns=\"https://sts.amazonaws.com/doc/2011-06-15/\"><{action}Result><Credentials><AccessKeyId>ASIAVIAPROXY</AccessKeyId><SecretAccessKey>proxied-secret</SecretAccessKey><SessionToken>proxied-token</SessionToken><Expiration>2030-01-01T12:00:00Z</Expiration></Credentials></{action}Result><ResponseMetadata><RequestId>test</RequestId></ResponseMetadata></{action}Response>"
    );
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/xml\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// Reads one HTTP request (head and a `content-length` body) and answers it.
async fn answer_one_request(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await.unwrap();
        if read == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).to_string();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length: ")
                        .map(str::to_owned)
                })
                .and_then(|length| length.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if body.len() >= length {
                stream.write_all(answer(&text).as_bytes()).await.unwrap();
                return Some(text);
            }
        }
    }
}

/// Reads an HTTP request head, up to and without the blank line.
async fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8_lossy(&head).trim_end().to_owned()
}

/// A listener on a port of its own, its `host:port` and what it records.
async fn listen() -> (TcpListener, String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address, Asked::default())
}

/// Records the first byte a client sends: 0x16 opens a TLS handshake.
async fn record_first_byte(stream: &mut TcpStream, log: &Asked) {
    let byte = stream.read_u8().await.unwrap();
    log.lock().unwrap().push(format!("first byte {byte:#04x}"));
}

/// An HTTP proxy that records each request line and answers the request
/// itself.
async fn http_proxy() -> (String, Asked) {
    let (listener, address, asked) = listen().await;
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let request = answer_one_request(&mut stream).await.unwrap();
            let line = request.lines().next().unwrap_or_default().to_owned();
            log.lock().unwrap().push(line);
        }
    });
    (format!("http://{address}"), asked)
}

/// An HTTP proxy that agrees to one CONNECT, recording its request line and
/// the first byte the client then sends through the tunnel.
async fn connect_proxy() -> (String, Asked) {
    let (listener, address, asked) = listen().await;
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let head = read_head(&mut stream).await;
            let line = head.lines().next().unwrap_or_default().to_owned();
            log.lock().unwrap().push(line);
            stream
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            record_first_byte(&mut stream, &log).await;
        }
    });
    (format!("http://{address}"), asked)
}

/// A SOCKS5 greeting without authentication and one CONNECT, answered with
/// success; the address it names, as `host:port`.
async fn accept_socks5(stream: &mut TcpStream) -> String {
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting).await.unwrap();
    let mut methods = vec![0u8; greeting[1] as usize];
    stream.read_exact(&mut methods).await.unwrap();
    stream.write_all(&[5, 0]).await.unwrap();
    let mut request = [0u8; 4];
    stream.read_exact(&mut request).await.unwrap();
    let host = match request[3] {
        1 => {
            let mut ip = [0u8; 4];
            stream.read_exact(&mut ip).await.unwrap();
            std::net::Ipv4Addr::from(ip).to_string()
        }
        4 => {
            let mut ip = [0u8; 16];
            stream.read_exact(&mut ip).await.unwrap();
            format!("[{}]", std::net::Ipv6Addr::from(ip))
        }
        _ => {
            let length = stream.read_u8().await.unwrap();
            let mut name = vec![0u8; length as usize];
            stream.read_exact(&mut name).await.unwrap();
            String::from_utf8(name).unwrap()
        }
    };
    let port = stream.read_u16().await.unwrap();
    stream
        .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    format!("{host}:{port}")
}

/// A SOCKS5 proxy (no authentication) that records the address each
/// CONNECT names and answers the request tunnelled to it itself.
async fn socks5_proxy() -> (String, Asked) {
    let (listener, address, asked) = listen().await;
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let target = accept_socks5(&mut stream).await;
            log.lock().unwrap().push(target);
            answer_one_request(&mut stream).await.unwrap();
        }
    });
    (address, asked)
}

/// A SOCKS5 proxy whose tunnel ends in a TLS server presenting a
/// self-signed certificate for `sts.kurama.test`, which nothing trusts. It
/// records the address asked for, the name the client sent (SNI), whether
/// the handshake completed, and what it read after one that did.
async fn socks5_to_an_untrusted_server() -> (String, Asked) {
    let certified = rcgen::generate_simple_self_signed(vec!["sts.kurama.test".to_owned()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into());
    let server = Arc::new(
        rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certified.cert.der().clone()], key)
        .unwrap(),
    );
    let (listener, address, asked) = listen().await;
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let target = accept_socks5(&mut stream).await;
            log.lock().unwrap().push(target);
            let acceptor =
                tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream);
            let start = acceptor.await.unwrap();
            let name = start
                .client_hello()
                .server_name()
                .unwrap_or("none")
                .to_owned();
            log.lock().unwrap().push(format!("sni {name}"));
            let outcome = match start.into_stream(Arc::clone(&server)).await {
                Err(_) => "handshake refused".to_owned(),
                Ok(mut tls) => {
                    let mut request = [0u8; 4096];
                    let read = tls.read(&mut request).await.unwrap_or(0);
                    format!("read {read} bytes after the handshake")
                }
            };
            log.lock().unwrap().push(outcome);
        }
    });
    (address, asked)
}

fn session_token_request() -> GetSessionTokenRequest {
    GetSessionTokenRequest {
        mfa_serial: "arn:aws:iam::123456789012:mfa/user".into(),
        mfa_token: "123456".into(),
        duration_seconds: 43200,
    }
}

fn asked(log: &Asked) -> Vec<String> {
    log.lock().unwrap().clone()
}

/// What `log` holds once it has `count` entries: a fake may record after
/// the client has already given up. Waits up to five seconds.
async fn asked_when(log: &Asked, count: usize) -> Vec<String> {
    for _ in 0..500 {
        if log.lock().unwrap().len() >= count {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    asked(log)
}

#[tokio::test]
async fn an_http_proxy_carries_get_session_token_and_the_session_signed_assume_role() {
    let (proxy, log) = http_proxy().await;
    let service = service(ENDPOINT, &proxy);
    let session = service
        .get_session_token(session_token_request())
        .await
        .unwrap();
    assert_eq!(session.access_key_id, "ASIAVIAPROXY");
    let mut request = AssumeRoleRequest::new("arn:aws:iam::123456789012:role/Dev", "s");
    request.source_credentials = Some(SourceCredentials {
        access_key_id: session.access_key_id,
        secret_access_key: session.secret_access_key,
        session_token: session.session_token,
    });
    StsOperations::assume_role(&service, request).await.unwrap();
    assert_eq!(
        asked(&log),
        [
            "POST http://sts.kurama.test:8080/ HTTP/1.1",
            "POST http://sts.kurama.test:8080/ HTTP/1.1"
        ]
    );
}

/// STS is an `https://` endpoint: the HTTP proxy is asked to CONNECT to it,
/// and what goes through the tunnel is a TLS handshake, not the request.
#[tokio::test]
async fn an_http_proxy_is_asked_to_connect_and_tls_goes_through_the_tunnel() {
    let (proxy, log) = connect_proxy().await;
    let result = service(TLS_ENDPOINT, &proxy)
        .get_session_token(session_token_request())
        .await;
    assert!(result.is_err(), "the fake speaks no TLS: {result:?}");
    assert_eq!(
        asked(&log),
        ["CONNECT sts.kurama.test:443 HTTP/1.1", "first byte 0x16"]
    );
}

/// An `https://` proxy is itself spoken to in TLS.
#[tokio::test]
async fn an_https_proxy_is_spoken_to_in_tls() {
    let (listener, address, log) = listen().await;
    let recorder = Arc::clone(&log);
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        record_first_byte(&mut stream, &recorder).await;
    });
    let result = service(ENDPOINT, &format!("https://{address}"))
        .get_session_token(session_token_request())
        .await;
    assert!(result.is_err(), "the fake speaks no TLS: {result:?}");
    assert_eq!(asked_when(&log, 1).await, ["first byte 0x16"]);
}

/// The tunnel is there and nothing comes back through it, or the proxy itself
/// says nothing.
#[rstest::rstest]
#[case::endpoint(true)]
#[case::proxy(false)]
#[tokio::test]
async fn a_silent_socks_proxy_ends_the_request_after_the_read_timeout(#[case] tunnel: bool) {
    let (listener, address, _) = listen().await;
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        if tunnel {
            accept_socks5(&mut stream).await;
        }
        std::future::pending::<()>().await;
    });
    let timeouts = TimeoutConfig::builder().read_timeout(Duration::from_millis(100));
    let config = (config(ENDPOINT).to_builder())
        .timeout_config(timeouts.build())
        .build();
    let service = service_of(&config, &format!("socks5h://{address}"));
    let request = service.get_session_token(session_token_request());
    let error = tokio::time::timeout(Duration::from_secs(20), request)
        .await
        .expect("the read timeout ends the request")
        .unwrap_err();
    assert!(
        (error.to_string()).contains("no answer within 100ms; check that the proxy is running"),
        "{error}"
    );
}

/// `socks5h` hands the proxy the endpoint's name, so kurama resolves
/// nothing: `sts.kurama.test` resolves nowhere.
#[tokio::test]
async fn a_socks5h_proxy_is_handed_the_host_name() {
    let (proxy, log) = socks5_proxy().await;
    let service = service(ENDPOINT, &format!("socks5h://{proxy}"));
    let session = service
        .get_session_token(session_token_request())
        .await
        .unwrap();
    assert_eq!(session.access_key_id, "ASIAVIAPROXY");
    assert_eq!(asked(&log), ["sts.kurama.test:8080"]);
}

/// `socks5` resolves the name here and hands the proxy the address.
#[tokio::test]
async fn a_socks5_proxy_is_handed_the_address_kurama_resolved() {
    let (proxy, log) = socks5_proxy().await;
    let service = service("http://localhost:8080", &format!("socks5://{proxy}"));
    service
        .get_session_token(session_token_request())
        .await
        .unwrap();
    let asked = asked(&log);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (host, port) = asked[0].rsplit_once(':').unwrap();
    assert_eq!(port, "8080");
    assert!(
        host.trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok(),
        "{asked:?}"
    );
}

/// TLS runs inside the SOCKS tunnel, named for the endpoint and checked
/// against the trusted roots: a certificate nothing trusts ends the
/// handshake, and no request is sent.
#[tokio::test]
async fn tls_in_a_socks_tunnel_refuses_a_certificate_nothing_trusts() {
    let (proxy, log) = socks5_to_an_untrusted_server().await;
    let result = service(TLS_ENDPOINT, &format!("socks5h://{proxy}"))
        .get_session_token(session_token_request())
        .await;
    assert!(result.is_err(), "an untrusted certificate was accepted");
    assert_eq!(
        asked_when(&log, 3).await,
        [
            "sts.kurama.test:443",
            "sni sts.kurama.test",
            "handshake refused"
        ]
    );
}

/// The roots TLS in a SOCKS tunnel trusts are the system's: an empty set
/// would refuse STS itself.
#[test]
fn the_system_roots_are_read() {
    assert!(!read_system_roots().is_empty());
}

/// A proxy nobody listens on fails the request, naming the key and the
/// proxy, as a service error and not an STS refusal.
#[rstest::rstest]
#[case("http")]
#[case("socks5h")]
#[tokio::test]
async fn an_unreachable_proxy_is_named_in_the_failure(#[case] scheme: &str) {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let proxy = format!("{scheme}://{address}");
    let result = service(ENDPOINT, &proxy)
        .get_session_token(session_token_request())
        .await;
    match result {
        Err(StsError::ServiceError(message)) => {
            assert!(message.contains("[aws] sts_proxy"), "{message}");
            assert!(message.contains(&address.to_string()), "{message}");
        }
        other => panic!("not a service error: {other:?}"),
    }
}

/// Every proxy the configuration accepts builds a client: nothing the
/// configuration let through is refused when the first request is sent.
#[rstest::rstest]
#[case("http://127.0.0.1:8118")]
#[case("https://proxy.example.com")]
#[case("http://[::1]:3128/")]
#[case("HTTP://Proxy.Example.com:8080/")]
#[case("socks5h://proxy.example.com:1080")]
#[case("socks5://[::1]")]
fn every_accepted_proxy_builds_a_client(#[case] value: &str) {
    build_http_client(&StsProxy::parse(value).unwrap());
}

/// Never sent anything: what [`Connectors`] hands out in a test.
#[derive(Debug)]
struct Unused;

impl HttpConnector for Unused {
    fn call(&self, _: HttpRequest) -> HttpConnectorFuture {
        unreachable!("the test sends nothing")
    }
}

/// Count connections through the SDK client, leaving each open so the
/// second request can reuse it or reveal that a new connector was made.
#[rstest::rstest]
#[case("http")]
#[case("socks5h")]
#[tokio::test]
async fn two_sts_requests_share_one_proxy_connection(#[case] scheme: &'static str) {
    let (listener, address, log) = listen().await;
    let connections = Arc::clone(&log);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let target = if scheme == "socks5h" {
                accept_socks5(&mut stream).await
            } else {
                "HTTP".to_owned()
            };
            connections.lock().unwrap().push(target);
            tokio::spawn(async move { while answer_one_request(&mut stream).await.is_some() {} });
        }
    });
    let service = service(ENDPOINT, &format!("{scheme}://{address}"));
    for _ in 0..2 {
        service
            .get_session_token(session_token_request())
            .await
            .unwrap();
    }
    assert_eq!(asked(&log).len(), 1);
}

/// One connector for each pair of timeouts, so GetSessionToken and
/// AssumeRole share one connection to the proxy.
#[test]
fn a_connector_is_made_once_for_each_pair_of_timeouts() {
    let connectors = Connectors::default();
    let made = AtomicUsize::new(0);
    let make = || {
        made.fetch_add(1, Ordering::SeqCst);
        SharedHttpConnector::new(Unused)
    };
    let settings = |connect: u64, read: u64| {
        HttpConnectorSettings::builder()
            .connect_timeout(Duration::from_secs(connect))
            .read_timeout(Duration::from_secs(read))
            .build()
    };
    connectors.get_or_make(&settings(3, 30), make);
    connectors.get_or_make(&settings(3, 30), make);
    assert_eq!(made.load(Ordering::SeqCst), 1);
    connectors.get_or_make(&settings(9, 30), make);
    connectors.get_or_make(&settings(3, 60), make);
    assert_eq!(made.load(Ordering::SeqCst), 3);
}
