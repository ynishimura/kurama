//! What a stop does to the statements a server gets, seen by a stand-in.

#[path = "../../tests/support/stand_in_postgres.rs"]
mod stand_in_postgres;

use std::sync::Arc;
use std::time::Duration;

use stand_in_postgres::{Cancel, StandIn};

use super::{Waited, wait_for_statement};
use crate::adapters::config::{DbAuth, DbEngine, DbTls, ServerDatabase};
use crate::adapters::database::server::{ServerAccess, ServerPassword};
use crate::adapters::database::{DbSession, DbTarget, Page};
use crate::domain::types::database::{DbLimits, DbOutcome, DbStatement};
use crate::domain::types::{DbUser, SecretRef};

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

/// How a statement stopped at `stop_at` ended.
struct Stopped {
    failure: String,
    /// Its connection is given up.
    abandoned: bool,
    left: DbOutcome,
    /// What the server saw of the statements and the transaction.
    seen: Vec<String>,
}

async fn stopped_at(stop_at: &'static str, answer: Cancel, work: Work) -> Stopped {
    let server = StandIn::start(stop_at, answer).await;
    let access = access(server.port);
    stop(server, access, work, false).await
}

/// Stop the statement the server holds, once or, where the caller has no
/// patience, again when the server was asked to cancel it. A read is ended
/// the way the explorer ends it before the next one.
async fn stop(server: Arc<StandIn>, access: ServerAccess, work: Work, again: bool) -> Stopped {
    let writes = matches!(work, Work::Change);
    let limits = DbLimits::default();
    let mut session = DbSession::open(DbTarget::Server(Box::new(access)), &limits, writes)
        .await
        .unwrap();
    server.take_seen();
    let changes = ["DELETE FROM a", "DELETE FROM b"].map(|sql| DbStatement {
        sql: sql.into(),
        params: vec![],
    });
    let work = async |session: &mut DbSession| match work {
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
    };
    let mut interrupts = [
        Some(&server.reached),
        again.then_some(&server.asked_to_cancel),
    ]
    .into_iter()
    .flatten();
    let interrupt = || {
        let next = interrupts.next();
        async move {
            match next {
                Some(moment) => moment.notified().await,
                None => std::future::pending().await,
            }
        }
    };
    let waited = wait_for_statement(&mut session, work, 30, interrupt, writes);
    let Waited { outcome, abandoned } = tokio::time::timeout(Duration::from_secs(10), waited)
        .await
        .expect("a stop has an end");
    let left = session.transaction().outcome;
    if !writes && !abandoned {
        session.end_request().await.unwrap();
    }
    let seen = server
        .take_seen()
        .into_iter()
        .filter(|event| !event.contains("pg_cancel_backend") && !event.starts_with("run SET"));
    Stopped {
        failure: outcome.unwrap_err().to_string(),
        abandoned,
        left,
        seen: seen.collect(),
    }
}

/// The cancel arrives before there is anything to cancel, and the statement
/// that would have followed runs to its end.
#[tokio::test]
async fn db_a_statement_stopped_before_it_runs_is_not_sent() {
    const NEVER_RAN: &str = "the statement was interrupted and the database never ran it";
    let read = stopped_at("prepare SELECT slow", Cancel::Late, Work::Read).await;
    assert_eq!(
        read.seen,
        ["run BEGIN READ ONLY", "prepare SELECT slow", "run ROLLBACK"]
    );
    assert_eq!((read.failure.as_str(), read.abandoned), (NEVER_RAN, false));

    // The lists of the screen are prepared once and in the same place.
    let list = stopped_at("prepare SELECT table", Cancel::Late, Work::List).await;
    assert_eq!(list.seen.len(), 1, "{:?}", list.seen);
    assert_eq!((list.failure.as_str(), list.abandoned), (NEVER_RAN, false));
    let list = stopped_at("run SELECT table", Cancel::Late, Work::List).await;
    assert_eq!(list.seen.len(), 2, "{:?}", list.seen);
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
        let change = stopped_at(stop_at, Cancel::Late, Work::Change).await;
        let expected = [&all[..=last], &["run ROLLBACK"]].concat();
        assert_eq!(change.seen, expected, "{stop_at}");
        assert_eq!(
            change.failure,
            "the statement was interrupted and the change was rolled back"
        );
        assert_eq!(change.left, DbOutcome::RolledBack);
    }
}

/// The cancel fails a statement that opens the read guard. PostgreSQL then
/// refuses everything until the transaction it is in ends, the next read too.
#[tokio::test]
async fn db_a_read_stopped_while_its_guard_opens_leaves_no_transaction() {
    let read = stopped_at(
        "run SET LOCAL statement_timeout",
        Cancel::Obeyed,
        Work::Read,
    )
    .await;
    assert_eq!(read.seen, ["run BEGIN READ ONLY", "run ROLLBACK"]);
    assert_eq!(
        read.failure,
        "the statement was interrupted and the database confirmed it stopped"
    );
}

/// A server that answers its COMMIT with the cancel has said that it kept
/// nothing: that is no unanswered commit.
#[tokio::test]
async fn db_a_commit_the_server_stopped_is_rolled_back() {
    let change = stopped_at("run COMMIT", Cancel::Obeyed, Work::Change).await;
    assert_eq!(change.seen.last().unwrap(), "run ROLLBACK");
    assert_eq!(
        change.failure,
        "the statement was interrupted and the change was rolled back"
    );
    assert_eq!(change.left, DbOutcome::RolledBack);
}

const NOT_CONFIRMED: &str =
    "the statement was interrupted and the database was not confirmed to have stopped it";
const NOT_COMMITTED: &str = "the statement was interrupted and no COMMIT was sent, \
     but the database did not confirm that it rolled the change back";
const UNKNOWN: &str =
    "the commit was sent and its answer never arrived, so what the database kept is unknown";

/// The server takes the second connection and the cancel, and says nothing;
/// or it says that it sent the stop, and the statement goes on.
#[rstest::rstest]
#[tokio::test]
async fn db_a_read_the_server_does_not_end_is_given_up(
    #[values(Cancel::Unanswered, Cancel::Ignored)] answer: Cancel,
) {
    let read = stopped_at("run SELECT slow", answer, Work::Read).await;
    assert_eq!(
        (read.failure.as_str(), read.abandoned),
        (NOT_CONFIRMED, true)
    );
}

/// A server that went silent answers no ROLLBACK either, so all that is known
/// of a change is whether its COMMIT was sent.
#[rstest::rstest]
#[case("run DELETE FROM a", NOT_COMMITTED, DbOutcome::NotCommitted)]
#[case("run COMMIT", UNKNOWN, DbOutcome::Unknown)]
#[tokio::test]
async fn db_a_change_the_server_does_not_end_is_given_up(
    #[case] stop_at: &'static str,
    #[case] failure: &str,
    #[case] left: DbOutcome,
    #[values(Cancel::Unanswered, Cancel::Ignored)] answer: Cancel,
) {
    let change = stopped_at(stop_at, answer, Work::Change).await;
    assert_eq!((change.failure.as_str(), change.abandoned), (failure, true));
    assert_eq!(change.left, left);
    assert_eq!(change.seen.last().unwrap(), stop_at);
}

/// The first interrupt gives the database the time a connection may take, a
/// minute here. The second one ends the wait at once.
#[rstest::rstest]
#[tokio::test]
async fn db_a_second_interrupt_ends_the_wait_at_once(
    #[values(Cancel::Unanswered, Cancel::Ignored)] answer: Cancel,
) {
    let server = StandIn::start("run COMMIT", answer).await;
    let mut access = access(server.port);
    access.database.connect_timeout_secs = 60;
    let change = stop(server, access, Work::Change, true).await;
    assert_eq!((change.failure.as_str(), change.abandoned), (UNKNOWN, true));
    assert_eq!(change.left, DbOutcome::Unknown);
}
