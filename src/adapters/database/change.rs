//! One change in one transaction, on every engine: its statements in order, the
//! bound on their rows, then the COMMIT or the ROLLBACK, and what is known of it
//! when one of them gets no answer.
use crate::domain::types::database::{
    DbError, DbFailure, DbLimits, DbOutcome, DbResult, DbStatement, DbStatementResult, StatementEnd,
};

/// How far a change came. The session holds it: whoever gives the change up has
/// dropped the future that ran it.
pub(super) struct Progress {
    /// What the change leaves behind if nothing follows. It is set before each
    /// step that changes it.
    pub outcome: DbOutcome,
    /// What went wrong, as long as the ROLLBACK after it has no answer.
    pub failure: Option<DbError>,
}

impl Progress {
    pub fn new() -> Self {
        Self {
            outcome: DbOutcome::NotStarted,
            failure: None,
        }
    }
}

/// Which rows a statement is held to.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Count {
    /// None: there is no bound.
    Nothing,
    /// Those it changed, also through others.
    Statement,
    /// Of the last statement: with those that wait for the COMMIT.
    Rest,
}

/// What an engine gives a change. [`run_change`] decides what follows what.
pub(super) trait Transaction {
    fn progress(&mut self) -> &mut Progress;
    /// The engine stops the statement it is running and knows nothing of the
    /// next one, so a change asks for itself.
    fn stop_was_asked(&self) -> bool;
    /// Open the transaction, and set the outcome as soon as one may be open.
    async fn begin(&mut self, limits: &DbLimits) -> Result<(), DbError>;
    /// Run one statement to its end.
    async fn run_statement(
        &mut self,
        statement: &DbStatement,
        limits: &DbLimits,
        count: Count,
    ) -> Result<Ran, DbError>;
    async fn commit(&mut self) -> Result<(), DbError>;
    async fn roll_back(&mut self) -> Result<(), DbError>;
}

/// What a statement of a change did.
pub(super) struct Ran {
    /// Without a column where it returned nothing.
    pub result: DbResult,
    /// The number the engine answers the statement with.
    pub rows_affected: u64,
    /// The rows it changed, also through others, where the engine counts them.
    pub reached: u64,
}

/// Every statement of one change, in one transaction. The outcome of the
/// `session` says what became of it, also when this fails.
pub(super) async fn run_change(
    session: &mut impl Transaction,
    statements: &[DbStatement],
    limits: &DbLimits,
    commit: bool,
    max_affected_rows: Option<u64>,
) -> Result<Vec<DbStatementResult>, DbError> {
    let mut changed = run_statements(session, statements, limits, max_affected_rows).await;
    if commit && changed.is_ok() {
        // The last moment a stop can still mean "keep nothing".
        changed = refuse_after_a_stop(session).and(changed);
    }
    let done = match changed {
        Ok(done) if commit => done,
        Ok(done) => return undo(session).await.map(|()| done),
        Err(error) => return Err(undo_after(session, error).await),
    };
    // Its answer may never come.
    session.progress().outcome = DbOutcome::Unknown;
    match read_commit_answer(session.commit().await) {
        Ok(()) => {
            session.progress().outcome = DbOutcome::Committed;
            Ok(done)
        }
        Err(unknown @ DbError::Failed(DbFailure::CommitUnknown)) => Err(unknown),
        Err(refused) => Err(undo_after(session, refused).await),
    }
}

async fn run_statements(
    session: &mut impl Transaction,
    statements: &[DbStatement],
    limits: &DbLimits,
    max_affected_rows: Option<u64>,
) -> Result<Vec<DbStatementResult>, DbError> {
    session.begin(limits).await?;
    let mut done = Vec::with_capacity(statements.len());
    for (index, statement) in statements.iter().enumerate() {
        refuse_after_a_stop(session)?;
        let count = match max_affected_rows {
            None => Count::Nothing,
            Some(_) if index + 1 < statements.len() => Count::Statement,
            Some(_) => Count::Rest,
        };
        let ran = session.run_statement(statement, limits, count);
        let ran = ran.await.map_err(|error| error.in_statement(index))?;
        if let Some(max) = max_affected_rows
            && ran.reached > max
        {
            return Err(DbFailure::AffectedRowsLimit {
                index,
                rows_affected: ran.reached,
                max,
                end: StatementEnd::NotCommitted,
            }
            .into());
        }
        done.push(DbStatementResult {
            index,
            rows_affected: ran.rows_affected,
            result: (!ran.result.columns.is_empty()).then_some(ran.result),
        });
    }
    Ok(done)
}

fn refuse_after_a_stop(session: &impl Transaction) -> Result<(), DbError> {
    if session.stop_was_asked() {
        return Err(DbFailure::Interrupted {
            end: StatementEnd::NotCommitted,
        }
        .into());
    }
    Ok(())
}

/// Roll back after `error`, which is the better answer, whatever becomes of the
/// ROLLBACK.
async fn undo_after(session: &mut impl Transaction, error: DbError) -> DbError {
    let progress = session.progress();
    if progress.outcome == DbOutcome::NotStarted {
        return error;
    }
    progress.outcome = DbOutcome::NotCommitted;
    progress.failure = Some(error);
    let undone = undo(session).await;
    let mut error = session.progress().failure.take().expect("kept above");
    if undone.is_ok() {
        error.confirm_rollback();
    }
    error
}

async fn undo(session: &mut impl Transaction) -> Result<(), DbError> {
    session.roll_back().await?;
    session.progress().outcome = DbOutcome::RolledBack;
    Ok(())
}

/// What the answer to a COMMIT means.
///
/// A commit that the database refused, stopped or never got the lock for kept
/// nothing, and saying so is safe. A commit that was sent and never answered, or
/// whose answer is that the connection ended, is the one case where nothing here
/// knows what the database did: only a read can tell, so the failure says exactly
/// that instead of guessing either way.
fn read_commit_answer(answer: Result<(), DbError>) -> Result<(), DbError> {
    match answer {
        Ok(()) => Ok(()),
        Err(DbError::Failed(DbFailure::Interrupted { .. })) => Err(DbFailure::Interrupted {
            end: StatementEnd::NotCommitted,
        }
        .into()),
        Err(DbError::Rejected(server)) if server.leaves_a_commit_open() => {
            Err(DbFailure::CommitUnknown.into())
        }
        Err(locked @ DbError::Failed(DbFailure::Locked)) => Err(locked),
        Err(DbError::Failed(_)) => Err(DbFailure::CommitUnknown.into()),
        Err(refused) => Err(refused),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::ServerError;

    #[test]
    fn db_a_commit_that_was_never_answered_is_the_only_unknown_one() {
        assert!(read_commit_answer(Ok(())).is_ok());
        // The database refused the commit: it kept nothing, and it said so.
        let refused = DbError::Rejected(ServerError::new("40001", "deadlock detected"));
        assert!(matches!(
            read_commit_answer(Err(refused)),
            Err(DbError::Rejected(_))
        ));
        // The database stopped its commit, or never got the lock for it.
        let stopped = DbError::Failed(DbFailure::Interrupted {
            end: StatementEnd::Stopped,
        });
        assert!(matches!(
            read_commit_answer(Err(stopped)),
            Err(DbError::Failed(DbFailure::Interrupted {
                end: StatementEnd::NotCommitted
            }))
        ));
        assert!(matches!(
            read_commit_answer(Err(DbError::Failed(DbFailure::Locked))),
            Err(DbError::Failed(DbFailure::Locked))
        ));
        // The commit went out and nothing came back.
        for ended in [
            DbFailure::Disconnected,
            DbFailure::Timeout {
                seconds: 30,
                end: StatementEnd::NotConfirmed,
            },
        ] {
            let unknown = read_commit_answer(Err(DbError::Failed(ended)));
            assert!(
                matches!(unknown, Err(DbError::Failed(DbFailure::CommitUnknown))),
                "a commit whose answer never arrived is not a rollback"
            );
        }
    }
}
