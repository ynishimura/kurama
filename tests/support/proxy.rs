//! The fake proxy at `{proxy}` in a scenario's config: an HTTP forward proxy and a SOCKS5 proxy on one port, which records the host each request asks it for and passes the request on to the fakes.
//!
//! The first byte a client sends says which: a SOCKS5 greeting starts with
//! 5, an HTTP request with a letter. An HTTP request names its target in
//! absolute form (`POST http://127.0.0.1:PORT/ HTTP/1.1`), as a client
//! writes it to a proxy for a plain-HTTP endpoint; a SOCKS5 CONNECT names a
//! host name (`socks5h`) or an address (`socks5`). Every host lives on the
//! fakes' loopback address: the proxy connects to `127.0.0.1` at the port the
//! request asked for, so a name nothing resolves still reaches the fake STS,
//! and only through the proxy. Either way the proxy passes on one request
//! with `Connection: close`, so a client that keeps its connections opens a
//! new one for the next request, and that one is recorded too.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The hosts the proxy was asked for, in order.
pub type Asked = Arc<Mutex<Vec<String>>>;

/// Starts the proxy on the current runtime; `host:port` and what it records.
pub async fn start() -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let asked = Asked::default();
    let log = Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(carry(client, Arc::clone(&log)));
        }
    });
    (address, asked)
}

/// One client connection: what it asks for is recorded before anything is
/// passed on, so a request the fakes cannot answer is still seen.
async fn carry(mut client: TcpStream, log: Asked) {
    let mut first = [0u8; 1];
    if client.peek(&mut first).await.unwrap_or(0) == 0 {
        return;
    }
    let opened = if first[0] == 5 {
        open_socks5(&mut client, &log).await
    } else {
        open_http(&mut client, &log).await
    };
    if let Some(mut upstream) = opened {
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    }
}

/// A SOCKS5 greeting without authentication, then one CONNECT: the host it
/// names is recorded, the answer is success, and the plain HTTP request that
/// comes through the tunnel goes on to the fakes.
async fn open_socks5(client: &mut TcpStream, log: &Asked) -> Option<TcpStream> {
    let mut greeting = [0u8; 2];
    client.read_exact(&mut greeting).await.ok()?;
    let mut methods = vec![0u8; usize::from(greeting[1])];
    client.read_exact(&mut methods).await.ok()?;
    client.write_all(&[5, 0]).await.ok()?;
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await.ok()?;
    let host = match request[3] {
        1 => {
            let mut address = [0u8; 4];
            client.read_exact(&mut address).await.ok()?;
            std::net::Ipv4Addr::from(address).to_string()
        }
        4 => {
            let mut address = [0u8; 16];
            client.read_exact(&mut address).await.ok()?;
            std::net::Ipv6Addr::from(address).to_string()
        }
        _ => {
            let mut name = vec![0u8; usize::from(client.read_u8().await.ok()?)];
            client.read_exact(&mut name).await.ok()?;
            String::from_utf8_lossy(&name).into_owned()
        }
    };
    let port = client.read_u16().await.ok()?;
    log.lock().unwrap().push(host);
    client
        .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
        .await
        .ok()?;
    let (head, rest) = read_head(client).await?;
    let request_line = head.split("\r\n").next()?.to_owned();
    send_once(port, &request_line, &head, &rest).await
}

/// One HTTP request in absolute form: its host is recorded, and it goes on
/// to the fakes in origin form.
async fn open_http(client: &mut TcpStream, log: &Asked) -> Option<TcpStream> {
    let (head, rest) = read_head(client).await?;
    let mut request_line = head.split("\r\n").next()?.split(' ');
    let (method, target, version) = (
        request_line.next()?,
        request_line.next()?,
        request_line.next()?,
    );
    let url = url::Url::parse(target).ok()?;
    log.lock().unwrap().push(url.host_str()?.to_owned());
    let origin_form = format!("{method} {} {version}", &url[url::Position::BeforePath..]);
    send_once(url.port_or_known_default()?, &origin_form, &head, &rest).await
}

/// The head of the request a client sends, through its blank line, and what
/// it sent after it.
async fn read_head(client: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut received = Vec::new();
    let head_end = loop {
        let mut chunk = [0u8; 4096];
        let read = client.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        received.extend_from_slice(&chunk[..read]);
        if let Some(end) = received.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let rest = received.split_off(head_end);
    Some((String::from_utf8_lossy(&received).into_owned(), rest))
}

/// The request `head` with `request_line` first sent to the fakes at
/// `port` with `Connection: close`, then `rest`; the connection it went on.
async fn send_once(port: u16, request_line: &str, head: &str, rest: &[u8]) -> Option<TcpStream> {
    let mut forwarded = format!("{request_line}\r\n");
    for line in head.split("\r\n").skip(1).filter(|line| !line.is_empty()) {
        let name = line
            .split(':')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name != "connection" && name != "proxy-connection" {
            forwarded.push_str(line);
            forwarded.push_str("\r\n");
        }
    }
    forwarded.push_str("connection: close\r\n\r\n");
    let mut upstream = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    upstream.write_all(forwarded.as_bytes()).await.ok()?;
    upstream.write_all(rest).await.ok()?;
    Some(upstream)
}
