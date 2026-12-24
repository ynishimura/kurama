//! What a stop does to the statements a server gets, seen by a stand-in that
//! speaks as much of the PostgreSQL protocol as kurama uses: a real server
//! cannot be held at the moment that matters.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::{Waited, wait_for_statement};
use crate::adapters::config::{DbAuth, DbEngine, DbTls, ServerDatabase};
use crate::adapters::database::server::{ServerAccess, ServerPassword};
use crate::adapters::database::{DbSession, DbTarget, Page};
use crate::domain::types::database::{DbLimits, DbStatement};
use crate::domain::types::{DbUser, SecretRef};

const CANCEL: &str = "run SELECT pg_cancel_backend($1)";

/// What the cancel of the statement held at `stop_at` does.
#[derive(Clone, Copy, PartialEq)]
enum Cancel {
    /// It comes too late: the statement ends as if nobody had asked.
    Late,
    /// The statement fails, and the transaction with it. Only a statement of
    /// kurama's own, which has no parameters, is failed here.
    Obeyed,
    /// The server says nothing, to the cancel or to the statement.
    Unanswered,
}

/// Holds its answer to `stop_at` until it was asked to cancel.
struct StandIn {
    stop_at: &'static str,
    cancel: Cancel,
    seen: Mutex<Vec<String>>,
    reached: Notify,
    cancelled: Notify,
}

impl StandIn {
    async fn start(stop_at: &'static str, cancel: Cancel) -> (Arc<Self>, ServerAccess) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let access = access(listener.local_addr().unwrap().port());
        let server = Arc::new(Self {
            stop_at,
            cancel,
            seen: Mutex::default(),
            reached: Notify::new(),
            cancelled: Notify::new(),
        });
        let accepting = server.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let server = accepting.clone();
                tokio::spawn(async move { server.answer(socket).await });
            }
        });
        (server, access)
    }

    async fn sees(&self, event: String) {
        self.seen.lock().unwrap().push(event.clone());
        if event.starts_with(self.stop_at) {
            self.reached.notify_one();
            self.cancelled.notified().await;
        } else if event == CANCEL {
            self.cancelled.notify_one();
            if self.cancel == Cancel::Unanswered {
                std::future::pending::<()>().await;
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

fn access(port: u16) -> ServerAccess {
    ServerAccess {
        database: ServerDatabase {
            engine: DbEngine::Postgresql,
            host: "db.example.com".into(),
            port,
            database: "app".into(),
            username: DbUser::Named("reader".into()),
            auth: DbAuth::Password(SecretRef::OnePassword("op://Agent/db/password".into())),
            tls: DbTls::Disable,
            ca_file: None,
            connect_timeout_secs: 1,
            allow_write: true,
            tunnel: None,
            limits: DbLimits::default(),
            aurora_dsql: false,
        },
        tunnel_port: Some(port),
        username: "reader".into(),
        password: ServerPassword::Fixed("unused".into()),
    }
}

#[derive(Clone, Copy)]
enum Work {
    Read,
    List,
    Change,
}

/// The failure of a statement stopped at `stop_at`, whether its connection is
/// given up, and what the server saw of the statements and the transaction. A
/// read is ended the way the explorer ends it before the next one.
async fn stopped_at(
    stop_at: &'static str,
    answer: Cancel,
    work: Work,
) -> (String, bool, Vec<String>) {
    let writes = matches!(work, Work::Change);
    let limits = DbLimits::default();
    let (server, access) = StandIn::start(stop_at, answer).await;
    let mut session = DbSession::open(DbTarget::Server(Box::new(access)), &limits, writes)
        .await
        .unwrap();
    server.seen.lock().unwrap().clear();
    let cancel = session.cancellation();
    let interrupt = server.reached.notified();
    let changes = ["DELETE FROM a", "DELETE FROM b"].map(|sql| DbStatement {
        sql: sql.into(),
        params: vec![],
    });
    let work = async {
        match work {
            Work::Read => {
                let read = session.query("SELECT slow", &[], &limits);
                read.await.map(|_| ())
            }
            Work::List => {
                let page = Page {
                    after: None,
                    limit: 1,
                };
                session.tables(None, &page).await.map(|_| ())
            }
            Work::Change => {
                let change = session.execute(&changes, &limits, true, None);
                change.await.map(|_| ())
            }
        }
    };
    let waited = wait_for_statement(work, &cancel, 30, interrupt, writes);
    let Waited { outcome, abandoned } = tokio::time::timeout(Duration::from_secs(10), waited)
        .await
        .expect("a stop has an end");
    if !writes && !abandoned {
        session.end_request().await.unwrap();
    }
    let seen = server.seen.lock().unwrap().clone();
    let seen = seen
        .into_iter()
        .filter(|event| !event.contains("pg_cancel_backend") && !event.starts_with("run SET"));
    (outcome.unwrap_err().to_string(), abandoned, seen.collect())
}

/// The cancel arrives before there is anything to cancel, and the statement
/// that would have followed runs to its end.
#[tokio::test]
async fn db_a_statement_stopped_before_it_runs_is_not_sent() {
    const NEVER_RAN: &str = "the statement was interrupted and the database never ran it";
    let (failure, abandoned, seen) =
        stopped_at("prepare SELECT slow", Cancel::Late, Work::Read).await;
    assert_eq!(
        seen,
        ["run BEGIN READ ONLY", "prepare SELECT slow", "run ROLLBACK"]
    );
    assert_eq!((failure.as_str(), abandoned), (NEVER_RAN, false));

    // The lists of the screen are prepared once and in the same place.
    let (failure, abandoned, seen) =
        stopped_at("prepare SELECT table", Cancel::Late, Work::List).await;
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!((failure.as_str(), abandoned), (NEVER_RAN, false));
    let (_, _, seen) = stopped_at("run SELECT table", Cancel::Late, Work::List).await;
    assert_eq!(seen.len(), 2, "{seen:?}");
}

/// Between two statements, and between the last one and the COMMIT, a cancel
/// stops nothing: the session does.
#[tokio::test]
async fn db_a_change_that_was_stopped_sends_no_further_statement_and_no_commit() {
    let all = [
        "run BEGIN",
        "prepare DELETE FROM a",
        "run DELETE FROM a",
        "prepare DELETE FROM b",
        "run DELETE FROM b",
    ];
    for (last, stop_at) in all.into_iter().enumerate() {
        let (failure, _, seen) = stopped_at(stop_at, Cancel::Late, Work::Change).await;
        let expected = [&all[..=last], &["run ROLLBACK"]].concat();
        assert_eq!(seen, expected, "{stop_at}");
        assert_eq!(
            failure,
            "the statement was interrupted and the change was rolled back"
        );
    }
}

/// The cancel fails a statement that opens the read guard. PostgreSQL then
/// refuses everything until the transaction it is in ends, the next read too.
#[tokio::test]
async fn db_a_read_stopped_while_its_guard_opens_leaves_no_transaction() {
    let (failure, _, seen) = stopped_at(
        "run SET LOCAL statement_timeout",
        Cancel::Obeyed,
        Work::Read,
    )
    .await;
    assert_eq!(seen, ["run BEGIN READ ONLY", "run ROLLBACK"]);
    assert_eq!(
        failure,
        "the statement was interrupted and the database confirmed it stopped"
    );
}

/// A server that answers its COMMIT with the cancel has said that it kept
/// nothing: that is no unanswered commit.
#[tokio::test]
async fn db_a_commit_the_server_stopped_is_rolled_back() {
    let (failure, _, seen) = stopped_at("run COMMIT", Cancel::Obeyed, Work::Change).await;
    assert_eq!(seen.last().unwrap(), "run ROLLBACK");
    assert_eq!(
        failure,
        "the statement was interrupted and the change was rolled back"
    );
}

/// The server takes the second connection and the cancel, and says nothing.
#[tokio::test]
async fn db_a_cancel_without_an_answer_ends_the_wait() {
    let (failure, abandoned, _) =
        stopped_at("run SELECT slow", Cancel::Unanswered, Work::Read).await;
    assert_eq!(
        failure,
        "the statement was interrupted and the database was not confirmed to have stopped it"
    );
    assert!(abandoned);
}
