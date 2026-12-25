//! A stand-in for PostgreSQL that speaks as much of the protocol as kurama uses, and holds one statement at the moment that matters, which a real server cannot be made to do.
//!
//! The unit tests of the stop loop and the scenarios share it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

/// The event of a cancel that arrived.
pub const CANCEL: &str = "run SELECT pg_cancel_backend($1)";

/// What the cancel of the statement held at `stop_at` does.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // the scenarios do not use every one
pub enum Cancel {
    /// It comes too late: the statement ends as if nobody had asked.
    Late,
    /// The statement fails, and the transaction with it. Only a statement of
    /// kurama's own, which has no parameters, is failed here.
    Obeyed,
    /// The server says nothing, to the cancel or to the statement.
    Unanswered,
    /// The server says that it sent the stop, and the statement goes on:
    /// `pg_cancel_backend` answers for the signal, not for what obeys it.
    Ignored,
}

/// Holds its answer to `stop_at` until it was asked to cancel.
pub struct StandIn {
    pub port: u16,
    stop_at: &'static str,
    cancel: Cancel,
    seen: Mutex<Vec<String>>,
    /// The statement it holds has arrived.
    pub reached: Notify,
    pub asked_to_cancel: Notify,
    cancelled: Notify,
}

impl StandIn {
    pub async fn start(stop_at: &'static str, cancel: Cancel) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            stop_at,
            cancel,
            seen: Mutex::default(),
            reached: Notify::new(),
            cancelled: Notify::new(),
            asked_to_cancel: Notify::new(),
        });
        let accepting = server.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let server = accepting.clone();
                tokio::spawn(async move { server.answer(socket).await });
            }
        });
        server
    }

    /// Whether an event that starts with `event` came: `prepare SQL`, or
    /// `run SQL`.
    #[allow(dead_code)]
    pub fn has_seen(&self, event: &str) -> bool {
        let seen = self.seen.lock().unwrap();
        seen.iter().any(|seen| seen.starts_with(event))
    }

    /// The statements it got so far, without the ones it is about to get.
    #[allow(dead_code)]
    pub fn take_seen(&self) -> Vec<String> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }

    async fn sees(&self, event: String) {
        self.seen.lock().unwrap().push(event.clone());
        if event.starts_with(self.stop_at) {
            self.reached.notify_one();
            self.cancelled.notified().await;
        } else if event == CANCEL {
            self.asked_to_cancel.notify_one();
            match self.cancel {
                Cancel::Late | Cancel::Obeyed => self.cancelled.notify_one(),
                Cancel::Ignored => {}
                Cancel::Unanswered => std::future::pending().await,
            }
        }
    }

    async fn answer(&self, mut socket: TcpStream) -> std::io::Result<()> {
        read_body(&mut socket).await?;
        send(&mut socket, b'R', &0_i32.to_be_bytes()).await?;
        send(&mut socket, b'Z', b"I").await?;
        let mut prepared = HashMap::new();
        let mut sql = String::new();
        loop {
            let kind = socket.read_u8().await?;
            let body = read_body(&mut socket).await?;
            let text = |index: usize| {
                let part = body.split(|byte| *byte == 0).nth(index).unwrap();
                String::from_utf8_lossy(part).into_owned()
            };
            match kind {
                b'Q' => {
                    let event = format!("run {}", text(0));
                    self.sees(event.clone()).await;
                    if self.cancel == Cancel::Obeyed && event.starts_with(self.stop_at) {
                        send(&mut socket, b'E', b"SERROR\0C57014\0Mcanceled\0\0").await?;
                        send(&mut socket, b'Z', b"E").await?;
                    } else {
                        send(&mut socket, b'C', b"DONE\0").await?;
                        send(&mut socket, b'Z', b"T").await?;
                    }
                }
                b'P' => {
                    self.sees(format!("prepare {}", text(1))).await;
                    prepared.insert(text(0), text(1));
                    send(&mut socket, b'1', &[]).await?;
                }
                b'D' => {
                    send(&mut socket, b't', &[0, 0]).await?;
                    match column_of(&prepared[&text(0)[1..]]) {
                        Some((kind, _)) => {
                            let column = [&[0, 1, b'x', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, kind][..]];
                            let rest = [0, 4, 255, 255, 255, 255, 0, 1];
                            send(&mut socket, b'T', &[column[0], &rest].concat()).await?;
                        }
                        None => send(&mut socket, b'n', &[]).await?,
                    }
                }
                b'B' => {
                    sql = prepared[&text(1)].clone();
                    send(&mut socket, b'2', &[]).await?;
                }
                b'E' => {
                    self.sees(format!("run {sql}")).await;
                    if let Some((_, value)) = column_of(&sql) {
                        let length = (value.len() as i32).to_be_bytes();
                        let row = [&[0, 1][..], &length, value].concat();
                        send(&mut socket, b'D', &row).await?;
                    }
                    send(&mut socket, b'C', b"DONE\0").await?;
                }
                b'C' => send(&mut socket, b'3', &[]).await?,
                b'S' => send(&mut socket, b'Z', b"T").await?,
                _ => return Ok(()),
            }
        }
    }
}

/// The type and the binary value of the one column a statement returns.
fn column_of(sql: &str) -> Option<(u8, &'static [u8])> {
    match sql {
        "SHOW server_version" => Some((25, b"17")),
        "SELECT pg_cancel_backend($1)" => Some((16, &[1])),
        sql if sql.starts_with("SELECT") => Some((23, &[0, 0, 0, 7])),
        _ => None,
    }
}

async fn read_body(socket: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut body = vec![0; socket.read_i32().await? as usize - 4];
    socket.read_exact(&mut body).await?;
    Ok(body)
}

async fn send(socket: &mut TcpStream, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let length = (body.len() as i32 + 4).to_be_bytes();
    socket
        .write_all(&[&[kind][..], &length, body].concat())
        .await
}
