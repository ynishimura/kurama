//! A fake PostgreSQL or MySQL server that goes as far as the login: TLS with a certificate for the host a scenario names, then a refusal of the user, so a run whose login was refused is a run that accepted the certificate.
//!
//! Nothing after the login is imitated; `tests/real_db.rs` is where a real
//! server answers.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

/// What the server says to every login.
pub const LOGIN_REFUSED: &str = "the fake database refuses every login";

/// The protocol up to the login, which is where the two engines differ.
#[derive(Clone, Copy)]
pub enum Protocol {
    Postgresql,
    Mysql,
}

pub struct TlsDatabase {
    pub port: u16,
    logins: Arc<AtomicUsize>,
}

impl TlsDatabase {
    /// Starts the server on the current runtime and adds its self-signed
    /// certificate for `host` to `ca_file`, which a `[db.*]` section trusts.
    pub async fn start(protocol: Protocol, host: &str, ca_file: &Path) -> Self {
        let (certificate, acceptor) = self_signed(host);
        trust(ca_file, &certificate);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let logins = Arc::<AtomicUsize>::default();
        let seen = Arc::clone(&logins);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // A client that refuses the certificate ends the connection.
                let _ = match protocol {
                    Protocol::Postgresql => refuse_postgresql(stream, &acceptor, &seen).await,
                    Protocol::Mysql => refuse_mysql(stream, &acceptor, &seen).await,
                };
            }
        });
        Self { port, logins }
    }

    /// How many logins arrived, which is how many clients sent a user name.
    pub fn logins(&self) -> usize {
        self.logins.load(Ordering::SeqCst)
    }
}

/// A certificate for `host` that no authority signed, and what takes
/// connections with it.
pub fn self_signed(host: &str) -> (CertificateDer<'static>, TlsAcceptor) {
    let certified = rcgen::generate_simple_self_signed(vec![host.to_owned()]).unwrap();
    let certificate = certified.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .unwrap();
    (certificate, TlsAcceptor::from(Arc::new(config)))
}

/// One more certificate in the PEM file.
fn trust(ca_file: &Path, certificate: &[u8]) {
    let mut pem = std::fs::read_to_string(ca_file).unwrap_or_default();
    pem.push_str(&format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        base64::engine::general_purpose::STANDARD.encode(certificate)
    ));
    std::fs::write(ca_file, pem).unwrap();
}

/// `SSLRequest`, `S`, the handshake, the startup message, `ErrorResponse`.
async fn refuse_postgresql(
    mut stream: TcpStream,
    acceptor: &TlsAcceptor,
    logins: &AtomicUsize,
) -> std::io::Result<()> {
    stream.read_exact(&mut [0; 8]).await?;
    stream.write_all(b"S").await?;
    let mut tls = acceptor.accept(stream).await?;
    let length = tls.read_u32().await? as usize;
    tls.read_exact(&mut vec![0; length - 4]).await?;
    logins.fetch_add(1, Ordering::SeqCst);
    let fields = format!("SFATAL\0VFATAL\0C28000\0M{LOGIN_REFUSED}\0\0");
    let mut answer = vec![b'E'];
    answer.extend((fields.len() as u32 + 4).to_be_bytes());
    answer.extend(fields.as_bytes());
    end_with(tls, &answer).await
}

/// The server's greeting, `SSLRequest`, the handshake, the login, `ERR`.
async fn refuse_mysql(
    mut stream: TcpStream,
    acceptor: &TlsAcceptor,
    logins: &AtomicUsize,
) -> std::io::Result<()> {
    // CONNECT_WITH_DB, PROTOCOL_41, SSL, SECURE_CONNECTION and PLUGIN_AUTH.
    let capabilities = 0x0008_8a08_u32.to_le_bytes();
    let mut greeting = vec![10];
    greeting.extend(b"8.4.0\0");
    greeting.extend([1, 0, 0, 0]); // the connection id
    greeting.extend([b'n'; 8]); // the first part of the nonce
    greeting.push(0);
    greeting.extend(&capabilities[..2]);
    greeting.extend([255, 2, 0]); // the character set and the status
    greeting.extend(&capabilities[2..]);
    greeting.push(21); // the length of the nonce
    greeting.extend([0; 10]);
    greeting.extend([b'n'; 12]);
    greeting.push(0);
    greeting.extend(b"mysql_native_password\0");
    stream.write_all(&mysql_packet(0, &greeting)).await?;
    stream.read_exact(&mut [0; 4 + 32]).await?;
    let mut tls = acceptor.accept(stream).await?;
    let mut header = [0; 4];
    tls.read_exact(&mut header).await?;
    let length = u32::from_le_bytes([header[0], header[1], header[2], 0]) as usize;
    tls.read_exact(&mut vec![0; length]).await?;
    logins.fetch_add(1, Ordering::SeqCst);
    let mut answer = vec![0xff];
    answer.extend(1045_u16.to_le_bytes());
    answer.extend(b"#28000");
    answer.extend(LOGIN_REFUSED.as_bytes());
    end_with(tls, &mysql_packet(header[3] + 1, &answer)).await
}

fn mysql_packet(sequence: u8, payload: &[u8]) -> Vec<u8> {
    let mut packet = (payload.len() as u32).to_le_bytes().to_vec();
    packet[3] = sequence;
    packet.extend(payload);
    packet
}

async fn end_with(mut tls: TlsStream<TcpStream>, answer: &[u8]) -> std::io::Result<()> {
    tls.write_all(answer).await?;
    tls.shutdown().await
}
