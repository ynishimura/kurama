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

/// What becomes of the statement at `stop_at`. The first four hold it until a
/// cancel comes.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // the scenarios do not use every one
pub enum Answer {
    /// The cancel is too late: the statement ends as if nobody had asked.
    Late,
    /// The cancel fails the statement, and the transaction with it.
    Obeyed,
    /// The server says nothing, to the cancel or to the statement.
    Unanswered,
    /// The server says that it sent the stop, and the statement goes on:
    /// `pg_cancel_backend` answers for the signal, not for what obeys it.
    Ignored,
    /// The statement fails with this SQLSTATE. One that ends a connection
    /// ends this one.
    Refused(&'static str),
    /// The same, and the connection ends behind the failure.
    #[allow(dead_code)]
    RefusedAndLost(&'static str),
    /// The connection ends in place of an answer.
    Lost,
}

/// Answers `stop_at` as it was told, and everything else as PostgreSQL would.
///
/// The rows a statement changes are written behind it: `-- 1, 20, 100` says 1
/// in its answer, changes 20 more through others, and 100 when the deferred
/// triggers run. The number of a `SELECT` is the one of the rows it returns.
pub struct StandIn {
    pub port: u16,
    stop_at: &'static str,
    answer: Answer,
    seen: Mutex<Vec<String>>,
    /// The rows changed so far, and those that wait for the COMMIT.
    changed: Mutex<(u64, u64)>,
    /// The statement it holds has arrived.
    pub reached: Notify,
    pub asked_to_cancel: Notify,
    cancelled: Notify,
}

impl StandIn {
    pub async fn start(stop_at: &'static str, answer: Answer) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            stop_at,
            answer,
            seen: Mutex::default(),
            // The count is the one of the connection, and not of a change.
            changed: Mutex::new((1000, 0)),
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
            let holds = !matches!(
                self.answer,
                Answer::Refused(_) | Answer::RefusedAndLost(_) | Answer::Lost
            );
            if holds {
                self.cancelled.notified().await;
            }
        } else if event == CANCEL {
            self.asked_to_cancel.notify_one();
            match self.answer {
                Answer::Late | Answer::Obeyed => self.cancelled.notify_one(),
                Answer::Ignored | Answer::Refused(_) | Answer::RefusedAndLost(_) | Answer::Lost => {
                }
                Answer::Unanswered => std::future::pending().await,
            }
        }
    }

    /// Answer a statement that has run: with its failure, or with its row and
    /// how many rows it changed. `false` where the connection ends.
    async fn end(&self, socket: &mut TcpStream, sql: &str) -> std::io::Result<bool> {
        let event = format!("run {sql}");
        self.sees(event.clone()).await;
        let refused = match self.answer {
            _ if !event.starts_with(self.stop_at) => None,
            Answer::Lost => return Ok(false),
            Answer::Refused(code) | Answer::RefusedAndLost(code) => Some(code),
            Answer::Obeyed => Some("57014"),
            Answer::Late | Answer::Unanswered | Answer::Ignored => None,
        };
        if let Some(code) = refused {
            let error = format!("SERROR\0C{code}\0Mrefused\0\0");
            send(socket, b'E', error.as_bytes()).await?;
            let ends = matches!(self.answer, Answer::RefusedAndLost(_))
                || code.starts_with("08")
                || code.starts_with("57P");
            return Ok(!ends);
        }
        let own = self.change(sql);
        if let Some((_, value)) = self.column_of(sql) {
            let length = (value.len() as i32).to_be_bytes();
            let row = [&[0, 1][..], &length, &value].concat();
            send(socket, b'D', &row).await?;
        }
        send(socket, b'C', format!("DELETE {own}\0").as_bytes()).await?;
        Ok(true)
    }

    /// Count what the statement changes, and give the number it answers with.
    fn change(&self, sql: &str) -> u64 {
        let mut changed = self.changed.lock().unwrap();
        if sql == "SET CONSTRAINTS ALL IMMEDIATE" {
            changed.0 += std::mem::take(&mut changed.1);
        }
        let Some((_, rows)) = sql.split_once("-- ") else {
            return 0;
        };
        let mut rows = rows.split(", ").map(|rows| rows.parse().unwrap());
        let own: u64 = rows.next().unwrap();
        if !sql.starts_with("SELECT") {
            changed.0 += own;
        }
        changed.0 += rows.next().unwrap_or(0);
        changed.1 += rows.next().unwrap_or(0);
        own
    }

    /// The type and the value of the one column a statement returns: binary, and
    /// text for the count, which is asked for without preparing it.
    fn column_of(&self, sql: &str) -> Option<(u8, Vec<u8>)> {
        match sql {
            "SHOW server_version" => Some((25, b"17".to_vec())),
            "SELECT pg_cancel_backend($1)" => Some((16, vec![1])),
            sql if sql.contains("pg_stat_xact_user_tables") => {
                let changed = self.changed.lock().unwrap().0;
                Some((20, changed.to_string().into_bytes()))
            }
            sql if sql.starts_with("SELECT") => Some((23, vec![0, 0, 0, 7])),
            _ => None,
        }
    }

    async fn answer(&self, mut socket: TcpStream) -> std::io::Result<()> {
        read_body(&mut socket).await?;
        send(&mut socket, b'R', &0_i32.to_be_bytes()).await?;
        send(&mut socket, b'Z', b"I").await?;
        // The text of each statement, and how many parameters it was given.
        let mut prepared: HashMap<String, (String, u16)> = HashMap::new();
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
                    if let Some((kind, _)) = self.column_of(&text(0)) {
                        send(&mut socket, b'T', &described_column(kind, 0)).await?;
                    }
                    if !self.end(&mut socket, &text(0)).await? {
                        return Ok(());
                    }
                    send(&mut socket, b'Z', b"T").await?;
                }
                b'P' => {
                    self.sees(format!("prepare {}", text(1))).await;
                    let types = &body[text(0).len() + text(1).len() + 2..];
                    let given = u16::from_be_bytes([types[0], types[1]]);
                    prepared.insert(text(0), (text(1), given));
                    send(&mut socket, b'1', &[]).await?;
                }
                b'D' => {
                    let (sql, given) = &prepared[&text(0)[1..]];
                    let written = (1..=9).rev().find(|n| sql.contains(&format!("${n}")));
                    let parameters = written.unwrap_or(0).max(*given);
                    let types = [25_u32.to_be_bytes()].repeat(parameters.into()).concat();
                    let described = [&parameters.to_be_bytes()[..], &types].concat();
                    send(&mut socket, b't', &described).await?;
                    match self.column_of(sql) {
                        Some((kind, _)) => {
                            send(&mut socket, b'T', &described_column(kind, 1)).await?;
                        }
                        None => send(&mut socket, b'n', &[]).await?,
                    }
                }
                b'B' => {
                    sql = prepared[&text(1)].0.clone();
                    send(&mut socket, b'2', &[]).await?;
                }
                b'E' => {
                    if !self.end(&mut socket, &sql).await? {
                        return Ok(());
                    }
                }
                b'C' => send(&mut socket, b'3', &[]).await?,
                b'S' => send(&mut socket, b'Z', b"T").await?,
                _ => return Ok(()),
            }
        }
    }
}

/// One column `x` of the type `kind`, whose values are text (0) or binary (1).
fn described_column(kind: u8, format: u8) -> Vec<u8> {
    let name = [0, 1, b'x', 0];
    let origin = [0; 6];
    let rest = [0, 0, 0, kind, 0, 4, 255, 255, 255, 255, 0, format];
    [&name[..], &origin, &rest].concat()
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
