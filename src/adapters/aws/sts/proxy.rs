//! The HTTP client that sends STS requests through `[aws] sts_proxy`: the SDK's own connector for an HTTP proxy, and a SOCKS5 tunnel under TLS for a SOCKS one.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use aws_smithy_http_client::{Connector, proxy::ProxyConfig, tls};
use aws_smithy_runtime_api::client::http::{
    HttpConnector, HttpConnectorFuture, HttpConnectorSettings, SharedHttpClient,
    SharedHttpConnector, http_client_fn,
};
use aws_smithy_runtime_api::client::orchestrator::{HttpRequest, HttpResponse};
use aws_smithy_runtime_api::client::result::ConnectorError;
use aws_smithy_runtime_api::client::runtime_components::RuntimeComponents;
use aws_smithy_types::body::SdkBody;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector as TcpConnector;
use hyper_util::client::legacy::connect::proxy::SocksV5;
use hyper_util::rt::TokioExecutor;

use crate::adapters::config::aws::StsProxy;

/// TLS inside a SOCKS tunnel, made the first time one is opened and kept for
/// the process: reading the system's roots takes a noticeable time on macOS.
static TUNNEL_TLS: LazyLock<Arc<rustls::ClientConfig>> =
    LazyLock::new(|| Arc::new(build_tunnel_tls()));

/// The client every STS request goes through when `[aws] sts_proxy` names
/// `proxy`. It dials the URI `StsProxy::parse` read, so nothing the
/// configuration accepted is refused here.
pub(super) fn build_http_client(proxy: &StsProxy) -> SharedHttpClient {
    match proxy.clone() {
        StsProxy::Http { uri, .. } => {
            let proxy =
                ProxyConfig::all(uri).expect("StsProxy::parse read an http(s) URI with a host");
            reuse_connectors(move |settings, components| {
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
            uri, remote_dns, ..
        } => reuse_connectors(move |settings, _| {
            let mut tcp = TcpConnector::new();
            tcp.enforce_http(false);
            tcp.set_nodelay(true);
            tcp.set_connect_timeout(settings.connect_timeout());
            let socks = SocksV5::new(uri.clone(), tcp).local_dns(!remote_dns);
            let https = HttpsConnector::from((socks, Arc::clone(&TUNNEL_TLS)));
            SharedHttpConnector::new(SocksTunnel {
                client: Client::builder(TokioExecutor::new()).build(https),
                read_timeout: settings.read_timeout(),
            })
        }),
    }
}

/// A client that makes a connector the first time the SDK asks with a pair
/// of timeouts and hands the same one out after: GetSessionToken and
/// AssumeRole then share the connection to the proxy, as the SDK's own
/// client shares its connections.
fn reuse_connectors(
    make: impl Fn(&HttpConnectorSettings, &RuntimeComponents) -> SharedHttpConnector
    + Send
    + Sync
    + 'static,
) -> SharedHttpClient {
    let connectors = Connectors::default();
    http_client_fn(move |settings, components| {
        connectors.get_or_make(settings, || make(settings, components))
    })
}

/// The connect and read timeouts of a connector: the only settings it reads.
type Timeouts = (Option<Duration>, Option<Duration>);

/// The connectors made so far, by the timeouts they apply.
#[derive(Default)]
struct Connectors(Mutex<HashMap<Timeouts, SharedHttpConnector>>);

impl Connectors {
    fn get_or_make(
        &self,
        settings: &HttpConnectorSettings,
        make: impl FnOnce() -> SharedHttpConnector,
    ) -> SharedHttpConnector {
        let timeouts = (settings.connect_timeout(), settings.read_timeout());
        let mut connectors = self.0.lock().expect("no connector was made in a panic");
        connectors.entry(timeouts).or_insert_with(make).clone()
    }
}

/// TLS inside the SOCKS tunnel: the SDK's crypto provider and the system's
/// trusted roots, as its own HTTPS client has.
fn build_tunnel_tls() -> rustls::ClientConfig {
    rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("aws-lc-rs supports the default TLS versions")
    .with_root_certificates(read_system_roots())
    .with_no_client_auth()
}

/// The system's trusted roots; one that cannot be read or parsed is left
/// out, as the SDK's own client leaves it out.
fn read_system_roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    roots
}

/// Sends a request through a SOCKS5 tunnel to the endpoint, with TLS inside
/// it for an `https://` one.
#[derive(Debug)]
struct SocksTunnel {
    client: Client<HttpsConnector<SocksV5<TcpConnector>>, SdkBody>,
    read_timeout: Option<Duration>,
}

impl HttpConnector for SocksTunnel {
    fn call(&self, request: HttpRequest) -> HttpConnectorFuture {
        let client = self.client.clone();
        // Without one the SDK asks for no limit.
        let limit = self.read_timeout.unwrap_or(Duration::MAX);
        HttpConnectorFuture::new(async move {
            let request = request
                .try_into_http1x()
                .map_err(|error| ConnectorError::user(error.into()))?;
            let response = tokio::time::timeout(limit, client.request(request))
                .await
                .map_err(|_| ConnectorError::timeout(format!("no answer within {limit:?}").into()))?
                .map_err(|error| ConnectorError::io(error.into()))?;
            HttpResponse::try_from(response.map(SdkBody::from_body_1_x))
                .map_err(|error| ConnectorError::other(error.into(), None))
        })
    }
}

#[cfg(test)]
#[path = "proxy_tests.rs"]
mod tests;
