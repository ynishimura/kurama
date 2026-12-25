//! What a server gets of a change and of a stop, and what kurama says of its
//! answers, seen by a stand-in.

#[path = "../../tests/support/stand_in_postgres.rs"]
mod stand_in_postgres;

use std::sync::Arc;
use std::time::Duration;

use stand_in_postgres::{Answer, StandIn};

use super::{Waited, wait_for_statement};
use crate::adapters::config::{DbAuth, DbEngine, DbTls, ServerDatabase};
use crate::adapters::database::server::{ServerAccess, ServerPassword};
use crate::adapters::database::{DbSession, DbTarget, Page};
use crate::domain::types::database::{DbLimits, DbOutcome, DbStatement, DbStatementResult};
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

async fn stopped_at(stop_at: &'static str, answer: Answer, work: Work) -> Stopped {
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

/// How a change ended that nobody stopped, under a deadline of a second.
struct Changed {
    outcome: Result<Vec<DbStatementResult>, String>,
    left: DbOutcome,
    seen: Vec<String>,
}

async fn commit(server: &StandIn, statements: &[(&str, &[&str])], max: Option<u64>) -> Changed {
    let limits = DbLimits::default();
    let access = access(server.port);
    let target = DbTarget::Server(Box::new(access));
    let mut session = DbSession::open(target, &limits, true).await.unwrap();
    server.take_seen();
    let statements: Vec<_> = statements
        .iter()
        .map(|(sql, params)| DbStatement {
            sql: (*sql).to_owned(),
            params: params.iter().map(|text| Some((*text).into())).collect(),
        })
        .collect();
    let work = async |session: &mut DbSession| {
        let change = session.execute(&statements, &limits, true, max);
        change.await
    };
    let nobody = || std::future::pending();
    let waited = wait_for_statement(&mut session, work, 1, nobody, true).await;
    Changed {
        outcome: waited.outcome.map_err(|error| error.to_string()),
        left: session.transaction().outcome,
        seen: server.take_seen(),
    }
}

/// The server says how many parameters a statement takes, and no other number
/// of them runs it.
#[tokio::test]
async fn db_a_server_runs_a_statement_only_with_its_parameters() {
    let server = StandIn::start("nothing", Answer::Late).await;
    let sql = "DELETE FROM a WHERE id = $1 AND kind = $2";
    for (given, answer) in [
        (&["1"][..], Err("takes 2 and got 1")),
        (&["1", "2"], Ok(())),
        (&["1", "2", "3"], Err("takes 2 and got 3")),
    ] {
        let change = commit(&server, &[(sql, given)], None).await;
        let ran = change.seen.contains(&format!("run {sql}"));
        assert_eq!(ran, answer.is_ok(), "{given:?}");
        match (change.outcome, answer) {
            (Err(failure), Err(expected)) => assert!(failure.contains(expected), "{failure}"),
            (outcome, _) => assert!(outcome.is_ok() && ran, "{given:?}"),
        }
    }
}

/// The bound is held against what the server counted for this statement, or
/// against the number of its answer where that is larger.
#[rstest::rstest]
#[case::its_own_number(&["DELETE FROM a -- 3"], 3)]
#[case::with_what_a_trigger_changed(&["DELETE FROM a -- 1, 4"], 5)]
#[case::without_the_statement_before(&["DELETE FROM a -- 2", "DELETE FROM b -- 3"], 3)]
#[case::and_without_an_earlier_change(&["DELETE FROM a -- 0"], 0)]
#[tokio::test]
async fn db_a_server_holds_the_bound_against_the_rows_of_one_statement(
    #[case] statements: &[&str],
    #[case] reached: u64,
) {
    let server = StandIn::start("nothing", Answer::Late).await;
    let statements: Vec<(&str, &[&str])> = statements.iter().map(|sql| (*sql, &[][..])).collect();
    let allowed = commit(&server, &statements, Some(reached)).await;
    assert_eq!(allowed.outcome.unwrap().len(), statements.len());
    assert_eq!(allowed.left, DbOutcome::Committed);
    let Some(less) = reached.checked_sub(1) else {
        return;
    };
    let refused = commit(&server, &statements, Some(less)).await;
    let failure = refused.outcome.err().expect("a refusal");
    assert!(
        failure.contains(&format!(
            "would change {reached} rows, more than the {less}"
        )),
        "{failure}"
    );
    assert_eq!(refused.left, DbOutcome::RolledBack);
    assert!(!refused.seen.contains(&"run COMMIT".to_owned()));
}

/// A deferred trigger changes its rows at the COMMIT, after the last count. They
/// run before that count, and once: after the first of two rows that refer to
/// each other, a deferred key is not kept yet.
#[tokio::test]
async fn db_a_server_counts_deferred_triggers_behind_the_last_statement() {
    let server = StandIn::start("nothing", Answer::Late).await;
    let (first, last) = ("DELETE FROM a -- 1, 0, 100", "DELETE FROM b -- 2");
    let change: [(&str, &[&str]); 2] = [(first, &[]), (last, &[])];
    let refused = commit(&server, &change, Some(101)).await;
    let failure = refused.outcome.err().expect("a refusal");
    assert!(
        failure.contains("statement 1 would change 102 rows"),
        "{failure}"
    );
    assert_eq!(refused.left, DbOutcome::RolledBack);

    let allowed = commit(&server, &change, Some(102)).await;
    assert_eq!(allowed.left, DbOutcome::Committed);
    let own =
        [first, last, "SET CONSTRAINTS ALL IMMEDIATE", "COMMIT"].map(|sql| format!("run {sql}"));
    let ran: Vec<_> = allowed
        .seen
        .iter()
        .filter(|event| own.contains(event))
        .collect();
    assert_eq!(ran, own.iter().collect::<Vec<_>>());
    // Without a bound the COMMIT runs them, as in any other client.
    let unbounded = commit(&server, &change, None).await;
    assert!(!unbounded.seen.contains(&own[2]));
}

/// Each request to a server far away takes a tenth of a second, and the deadline
/// is one for the whole change.
#[tokio::test]
async fn db_a_bound_asks_for_the_count_once_for_each_statement() {
    let server = StandIn::start("nothing", Answer::Late).await;
    let change = [("DELETE FROM a -- 1", &[][..]); 3];
    let allowed = commit(&server, &change, Some(1)).await;
    assert_eq!(allowed.left, DbOutcome::Committed);
    let counts = allowed.seen.iter().filter(|sql| sql.contains("n_tup"));
    assert_eq!(counts.collect::<Vec<_>>().len(), 1 + change.len());
}

/// PostgreSQL answers a `SELECT` with the number of rows it returns.
#[tokio::test]
async fn db_a_select_in_a_change_changes_no_row() {
    let server = StandIn::start("nothing", Answer::Late).await;
    let read = commit(&server, &[("SELECT x -- 10", &[])], Some(5)).await;
    assert_eq!(read.outcome.unwrap()[0].rows_affected, 0);
    let calls = commit(&server, &[("SELECT f() -- 1, 6", &[])], Some(5)).await;
    assert!(
        calls
            .outcome
            .is_err_and(|error| error.contains("would change 6 rows"))
    );
}

/// A stop that comes while kurama counts, or too late for the statement, is
/// followed by the ROLLBACK and nothing else.
#[rstest::rstest]
#[case::while_it_counts("run SELECT coalesce(sum(n_tup", &["BEGIN", "ROLLBACK"])]
#[case::in_the_statement("run DELETE", &["BEGIN", "DELETE FROM a", "ROLLBACK"])]
#[tokio::test]
async fn db_a_stop_under_a_bound_runs_nothing_further(
    #[case] stop_at: &'static str,
    #[case] ran: &[&str],
) {
    let server = StandIn::start(stop_at, Answer::Late).await;
    let stopped = commit(&server, &[("DELETE FROM a", &[])], Some(9)).await;
    assert!(stopped.outcome.is_err());
    assert_eq!(stopped.left, DbOutcome::RolledBack);
    let seen = stopped
        .seen
        .iter()
        .filter_map(|event| event.strip_prefix("run "));
    let seen: Vec<_> = seen
        .filter(|sql| !sql.starts_with("SELECT") && !sql.starts_with("SET LOCAL"))
        .collect();
    assert_eq!(seen, ran);
}

/// What kurama itself asks before a statement and after a read has an end of
/// its own: no deadline of a statement runs then.
#[tokio::test]
async fn db_a_server_silent_before_or_after_a_statement_is_given_up() {
    let limits = DbLimits::default();
    let open = async |server: &StandIn| {
        let target = DbTarget::Server(Box::new(access(server.port)));
        let opened = DbSession::open(target, &limits, false);
        tokio::time::timeout(Duration::from_secs(10), opened)
            .await
            .expect("the opening has an end")
    };
    for asked in ["prepare SHOW server_version", "run SELECT pg_backend_pid"] {
        let server = StandIn::start(asked, Answer::Unanswered).await;
        let failure = open(&server).await.err().expect("a silent server");
        assert!(failure.to_string().contains("no answer from"), "{failure}");
    }
    let server = StandIn::start("run ROLLBACK", Answer::Unanswered).await;
    let mut session = open(&server).await.unwrap();
    session.query("SELECT 7", &[], &limits).await.unwrap();
    let failure = tokio::time::timeout(Duration::from_secs(10), session.end_request())
        .await
        .expect("the ROLLBACK has an end")
        .unwrap_err();
    assert!(failure.to_string().contains("no answer from"), "{failure}");
}

/// The cancel arrives before there is anything to cancel, and the statement
/// that would have followed runs to its end.
#[tokio::test]
async fn db_a_statement_stopped_before_it_runs_is_not_sent() {
    const NEVER_RAN: &str = "the statement was interrupted and the database never ran it";
    let read = stopped_at("prepare SELECT slow", Answer::Late, Work::Read).await;
    assert_eq!(
        read.seen,
        ["run BEGIN READ ONLY", "prepare SELECT slow", "run ROLLBACK"]
    );
    assert_eq!((read.failure.as_str(), read.abandoned), (NEVER_RAN, false));

    // The lists of the screen are prepared once and in the same place.
    let list = stopped_at("prepare SELECT table", Answer::Late, Work::List).await;
    assert_eq!(list.seen.len(), 1, "{:?}", list.seen);
    assert_eq!((list.failure.as_str(), list.abandoned), (NEVER_RAN, false));
    let list = stopped_at("run SELECT table", Answer::Late, Work::List).await;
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
        let change = stopped_at(stop_at, Answer::Late, Work::Change).await;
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
        Answer::Obeyed,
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
    let change = stopped_at("run COMMIT", Answer::Obeyed, Work::Change).await;
    assert_eq!(change.seen.last().unwrap(), "run ROLLBACK");
    assert_eq!(
        change.failure,
        "the statement was interrupted and the change was rolled back"
    );
    assert_eq!(change.left, DbOutcome::RolledBack);
}

/// Only a server that is still there says that its COMMIT failed. One that
/// ends the connection, or a pooler in front of it, may have kept the change.
#[rstest::rstest]
#[case(Answer::Lost, None)]
#[case(Answer::Refused("08006"), None)]
#[case(Answer::Refused("57P01"), None)]
#[case(Answer::Refused("40003"), None)]
#[case(Answer::Refused("40001"), Some("40001"))]
#[case(Answer::Refused("23503"), Some("23503"))]
#[tokio::test]
async fn db_a_commit_that_ended_the_connection_is_unknown(
    #[case] answer: Answer,
    #[case] refused: Option<&str>,
) {
    let server = StandIn::start("run COMMIT", answer).await;
    let change = commit(&server, &[("DELETE FROM a -- 1", &[])], None).await;
    let failure = change.outcome.err().expect("no answer that says committed");
    let (says, left) = match refused {
        Some(code) => (code, DbOutcome::RolledBack),
        None => (UNKNOWN, DbOutcome::Unknown),
    };
    assert!(failure.contains(says), "{failure}");
    assert_eq!(change.left, left);
}

/// The message and the outcome say the same of the change, and what went wrong
/// first is the message, also where the ROLLBACK is never answered.
#[rstest::rstest]
#[tokio::test]
async fn db_a_lost_rollback_keeps_the_failure_and_claims_nothing(
    #[values(Answer::Lost, Answer::Unanswered)] answer: Answer,
) {
    let server = StandIn::start("run ROLLBACK", answer).await;
    let change = commit(&server, &[("DELETE FROM a -- 2", &[])], Some(1)).await;
    assert_eq!(
        change.outcome.err().expect("over the bound"),
        "statement 0 would change 2 rows, more than the 1 it was allowed; the change was \
         not committed, but the database did not confirm that it rolled it back"
    );
    assert_eq!(change.left, DbOutcome::NotCommitted);
}

/// A COMMIT that was refused kept nothing, whatever becomes of the ROLLBACK.
#[tokio::test]
async fn db_a_refused_commit_whose_rollback_is_lost_is_not_committed() {
    let server = StandIn::start("run COMMIT", Answer::RefusedAndLost("23503")).await;
    let change = commit(&server, &[("DELETE FROM a -- 1", &[])], None).await;
    assert!(change.outcome.is_err_and(|error| error.contains("23503")));
    assert_eq!(change.left, DbOutcome::NotCommitted);
}

const NOT_CONFIRMED: &str =
    "the statement was interrupted and the database was not confirmed to have stopped it";
const NOT_COMMITTED: &str = "the statement was interrupted and the change was not \
     committed, but the database did not confirm that it rolled it back";
const UNKNOWN: &str =
    "the commit was sent and its outcome never arrived, so what the database kept is unknown";

/// The server takes the second connection and the cancel, and says nothing;
/// or it says that it sent the stop, and the statement goes on.
#[rstest::rstest]
#[tokio::test]
async fn db_a_read_the_server_does_not_end_is_given_up(
    #[values(Answer::Unanswered, Answer::Ignored)] answer: Answer,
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
    #[values(Answer::Unanswered, Answer::Ignored)] answer: Answer,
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
    #[values(Answer::Unanswered, Answer::Ignored)] answer: Answer,
) {
    let server = StandIn::start("run COMMIT", answer).await;
    let mut access = access(server.port);
    access.database.connect_timeout_secs = 60;
    let change = stop(server, access, Work::Change, true).await;
    assert_eq!((change.failure.as_str(), change.abandoned), (UNKNOWN, true));
    assert_eq!(change.left, DbOutcome::Unknown);
}
