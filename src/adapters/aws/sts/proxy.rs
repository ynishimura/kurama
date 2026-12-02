//! The HTTP client that sends STS requests through `[aws] sts_proxy`: the SDK's own connector for an HTTP proxy, and a SOCKS5 tunnel under TLS for a SOCKS one.

use std::sync::Arc;

use aws_smithy_http_client::{Connector, proxy::ProxyConfig, tls};
use aws_smithy_runtime_api::client::http::{
    HttpConnector, HttpConnectorFuture, SharedHttpClient, SharedHttpConnector, http_client_fn,
};
use aws_smithy_runtime_api::client::orchestrator::{HttpRequest, HttpResponse};
use aws_smithy_runtime_api::client::result::ConnectorError;
use aws_smithy_types::body::SdkBody;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector as TcpConnector;
use hyper_util::client::legacy::connect::proxy::SocksV5;
use hyper_util::rt::TokioExecutor;

use crate::adapters::config::aws::StsProxy;

/// The client every STS request goes through when `[aws] sts_proxy` names
/// `proxy`. A connector is made for each request with the SDK's connect
/// timeout for it.
pub(super) fn build_http_client(proxy: &StsProxy) -> SharedHttpClient {
    match proxy {
        StsProxy::Http { url } => {
            let proxy = ProxyConfig::all(url.as_str())
                .expect("[aws] sts_proxy was read as an http(s) URL with a host");
            http_client_fn(move |settings, components| {
                let mut connector = Connector::builder().connector_settings(settings.clone());
                connector.set_sleep_impl(components.sleep_impl());
                SharedHttpConnector::new(
                    connector
                        .proxy_config(proxy.clone())
                        .tls_provider(tls::Provider::Rustls(
                            tls::rustls_provider::CryptoMode::AwsLc,
                        ))
                        .build(),
                )
            })
        }
        StsProxy::Socks5 {
            address,
            remote_dns,
            ..
        } => {
            let proxy: hyper::Uri = format!("http://{address}")
                .parse()
                .expect("[aws] sts_proxy was read as a host and a port");
            let local_dns = !remote_dns;
            // Loaded once: reading the system's roots is slow on macOS.
            let tls = Arc::new(socks_tls_config());
            http_client_fn(move |settings, _| {
                let mut tcp = TcpConnector::new();
                tcp.enforce_http(false);
                tcp.set_connect_timeout(settings.connect_timeout());
                let socks = SocksV5::new(proxy.clone(), tcp).local_dns(local_dns);
                let https = HttpsConnector::from((socks, Arc::clone(&tls)));
                SharedHttpConnector::new(SocksTunnel {
                    client: Client::builder(TokioExecutor::new()).build(https),
                })
            })
        }
    }
}

/// TLS inside the SOCKS tunnel: the SDK's crypto provider and the system's
/// trusted roots, as its own HTTPS client has.
fn socks_tls_config() -> rustls::ClientConfig {
    let roots = rustls_native_certs_roots();
    rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("aws-lc-rs supports the default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth()
}

/// The system's trusted roots; one that does not parse is left out, as the
/// SDK's own client leaves it out.
fn rustls_native_certs_roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    let loaded = rustls_native_certs::load_native_certs();
    if !loaded.errors.is_empty() {
        tracing::warn!(errors = ?loaded.errors, "some system root certificates could not be read");
    }
    roots.add_parsable_certificates(loaded.certs);
    roots
}

/// Sends a request through a SOCKS5 tunnel to the endpoint, with TLS inside
/// it for an `https://` one.
#[derive(Debug)]
struct SocksTunnel {
    client: Client<HttpsConnector<SocksV5<TcpConnector>>, SdkBody>,
}

impl HttpConnector for SocksTunnel {
    fn call(&self, request: HttpRequest) -> HttpConnectorFuture {
        let client = self.client.clone();
        HttpConnectorFuture::new(async move {
            let request = request
                .try_into_http1x()
                .map_err(|error| ConnectorError::user(error.into()))?;
            let response = client
                .request(request)
                .await
                .map_err(|error| ConnectorError::io(error.into()))?;
            HttpResponse::try_from(response.map(SdkBody::from_body_1_x))
                .map_err(|error| ConnectorError::other(error.into(), None))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::aws::sts::service::StsService;
    use crate::ports::sts::{
        AssumeRoleRequest, GetSessionTokenRequest, SourceCredentials, StsError, StsOperations,
    };
    use aws_config::{BehaviorVersion, Region, SdkConfig};
    use aws_credential_types::Credentials;
    use aws_credential_types::provider::SharedCredentialsProvider;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// What a fake proxy was asked: the request line an HTTP proxy got, or
    /// the address a SOCKS5 one was asked to connect to.
    type Asked = Arc<Mutex<Vec<String>>>;

    /// An endpoint no resolver knows: only a proxy can reach it.
    const ENDPOINT: &str = "http://sts.kurama.test:8080";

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
        StsService::from_sdk_config(&config(endpoint), Some(StsProxy::parse(proxy).unwrap()))
    }

    /// The answer to the one STS request a fake proxy takes, built from the
    /// action the request named.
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
            "HTTP/1.1 200 OK\r\ncontent-type: text/xml\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// Reads one HTTP request (head and a `content-length` body) and answers it.
    async fn answer_one_request(stream: &mut TcpStream) -> String {
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = stream.read(&mut chunk).await.unwrap();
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
                if body.len() >= length || read == 0 {
                    stream.write_all(answer(&text).as_bytes()).await.unwrap();
                    return text;
                }
            }
        }
    }

    /// An HTTP proxy that records each request line and answers the
    /// request itself.
    async fn http_proxy() -> (String, Asked) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Asked::default();
        let log = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let request = answer_one_request(&mut stream).await;
                let line = request.lines().next().unwrap_or_default().to_owned();
                log.lock().unwrap().push(line);
            }
        });
        (url, asked)
    }

    /// A SOCKS5 proxy (no authentication) that records the address each
    /// CONNECT names, as `host:port`, and answers the request tunnelled to
    /// it itself.
    async fn socks5_proxy() -> (String, Asked) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let asked = Asked::default();
        let log = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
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
                log.lock().unwrap().push(format!("{host}:{port}"));
                stream
                    .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                    .await
                    .unwrap();
                answer_one_request(&mut stream).await;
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

    /// Every URL the configuration accepts for an HTTP proxy is one the
    /// SDK's proxy configuration takes, so building the client never fails.
    #[rstest::rstest]
    #[case("http://127.0.0.1:8118")]
    #[case("https://proxy.example.com")]
    #[case("http://[::1]:3128/")]
    #[case("HTTP://Proxy.Example.com:8080/path?query")]
    fn every_accepted_http_proxy_builds_a_client(#[case] value: &str) {
        build_http_client(&StsProxy::parse(value).unwrap());
    }
}
