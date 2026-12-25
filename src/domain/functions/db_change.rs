//! Whether every statement of a change stays in the transaction kurama opened for it, so that `--rollback` keeps nothing.
//!
//! Told from the first word of a statement, which decides what it is in all
//! three databases. How they read what may stand before it differs -- nested
//! comments, `/*! */`, where a line ends -- and a disagreement would hide a
//! `COMMIT`, so only blank space and `--` lines may.

use crate::domain::types::database::{DbStatement, InvalidDb};

/// The first words of what begins, ends or divides a transaction. `PREPARE
/// TRANSACTION` ends one.
const TRANSACTION: [&str; 9] = [
    "ABORT",
    "BEGIN",
    "COMMIT",
    "END",
    "PREPARE",
    "RELEASE",
    "ROLLBACK",
    "SAVEPOINT",
    "START",
];

/// What a setting that takes the rollback away has in its text: SQLite undoes a
/// change from its journal, and MySQL commits each statement by itself.
const SETTINGS: [(&str, &str); 2] = [("PRAGMA", "journal_mode"), ("SET", "autocommit")];

/// What MySQL can roll back. Everything else may commit on its own: DDL, but
/// also `SET`, `LOCK`, `ANALYZE`, and `CALL` of a procedure that does.
const MYSQL_ROLLS_BACK: [&str; 8] = [
    "DELETE", "INSERT", "REPLACE", "SELECT", "TABLE", "UPDATE", "VALUES", "WITH",
];

/// Refuse the first statement that would keep something whatever the call
/// decided, or change a file nobody configured.
pub fn check_change(
    statements: &[DbStatement],
    commit: bool,
    is_mysql: bool,
) -> Result<(), InvalidDb> {
    for (index, statement) in statements.iter().enumerate() {
        let word = first_word(&statement.sql)
            .ok_or(InvalidDb::StatementStart { index })?
            .to_ascii_uppercase();
        let text = statement.sql.to_ascii_lowercase();
        let takes_rollback_away = SETTINGS
            .iter()
            .any(|(first, setting)| word == *first && text.contains(setting));
        if TRANSACTION.contains(&word.as_str()) || takes_rollback_away {
            return Err(InvalidDb::OwnTransaction { index });
        }
        if word == "ATTACH" {
            return Err(InvalidDb::OtherFile { index });
        }
        if is_mysql && !commit && !MYSQL_ROLLS_BACK.contains(&word.as_str()) {
            return Err(InvalidDb::CannotRollBack { index });
        }
    }
    Ok(())
}

/// Refuse the first statement whose changes the server does not count, where
/// `max_affected_rows` bounds them: the bound would let any number pass. What
/// a function, a trigger or DDL changes is not told from the statement; the
/// guide says so.
pub fn check_counted(statements: &[DbStatement]) -> Result<(), InvalidDb> {
    // `EXPLAIN ANALYZE` runs what it explains, and counts the plan.
    let uncounted = ["CALL", "DO", "EXPLAIN", "TRUNCATE"];
    for (index, DbStatement { sql, .. }) in statements.iter().enumerate() {
        let is_one = |word: &str| {
            uncounted
                .iter()
                .any(|known| word.eq_ignore_ascii_case(known))
        };
        if first_word(sql).is_some_and(is_one) || may_change_in_a_with(sql) {
            return Err(InvalidDb::NotCounted { index });
        }
    }
    Ok(())
}

/// Whether a word for a change follows a `WITH`. PostgreSQL counts the
/// statement behind a `WITH` and none inside it. Which of the two the word
/// begins takes a parser to tell, so both are refused; a change without `WITH`
/// says the same.
fn may_change_in_a_with(sql: &str) -> bool {
    let mut words = sql
        .split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .peekable();
    while let Some(word) = words.next() {
        // `timestamp with time zone` is a type.
        if word == "WITH" && words.peek().is_none_or(|next| next != "TIME") {
            return words
                .any(|word| ["DELETE", "INSERT", "MERGE", "UPDATE"].contains(&word.as_str()));
        }
    }
    false
}

fn first_word(sql: &str) -> Option<&str> {
    let mut rest = sql.trim_ascii_start();
    while rest.starts_with("--") {
        let (comment, next) = rest.split_once('\n')?;
        // PostgreSQL ends the comment here and the others do not.
        if comment.trim_end_matches('\r').contains('\r') {
            return None;
        }
        rest = next.trim_ascii_start();
    }
    let end = rest
        .find(|character: char| !character.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(sql: &[&str], commit: bool, is_mysql: bool) -> Result<(), String> {
        let statements: Vec<DbStatement> = sql
            .iter()
            .map(|sql| DbStatement {
                sql: (*sql).to_owned(),
                params: vec![],
            })
            .collect();
        check_change(&statements, commit, is_mysql).map_err(|error| error.to_string())
    }

    #[rstest::rstest]
    fn no_statement_of_a_change_ends_its_transaction(
        #[values(
            "COMMIT",
            "commit;",
            " \t\r\n Commit/**/",
            "END",
            "ROLLBACK",
            "ROLLBACK TO a",
            "ABORT",
            "BEGIN",
            "START TRANSACTION",
            "SAVEPOINT a",
            "RELEASE a",
            "PREPARE TRANSACTION 'a'",
            "-- a note\nCOMMIT",
            "-- a note\r\n--\n  COMMIT",
            "PRAGMA journal_mode = memory",
            "pragma main.\"Journal_Mode\"(off)",
            "SET sql_mode = '', @@session.AutoCommit = 1"
        )]
        sql: &str,
        #[values(true, false)] commit: bool,
        #[values(true, false)] is_mysql: bool,
    ) {
        assert_eq!(
            check(&["DELETE FROM a", sql], commit, is_mysql),
            Err("statement 1 changes the transaction it runs in, which only --rollback and --commit decide".into())
        );
    }

    /// Each hides a `COMMIT` from one reading of what stands before it.
    #[rstest::rstest]
    fn what_databases_read_differently_may_not_stand_before_a_statement(
        #[values(
            ";COMMIT",
            "/* a */ COMMIT",
            "/* /* */ COMMIT -- */ SELECT 1",
            "/*! COMMIT */",
            "-- \rCOMMIT\nSELECT 1",
            "-- \rSELECT 1\nCOMMIT",
            "# a\nCOMMIT",
            "\u{b}COMMIT",
            "\u{feff}COMMIT",
            "(SELECT 1)",
            "-- only a comment",
            ""
        )]
        sql: &str,
    ) {
        assert_eq!(
            check(&[sql], true, false),
            Err("statement 0 does not start with a word; only blank lines and -- lines may stand before it".into())
        );
    }

    #[test]
    fn a_bound_takes_only_changes_the_server_counts() {
        let counted = |sql: &str| {
            let statement = DbStatement {
                sql: sql.to_owned(),
                params: vec![],
            };
            check_counted(&[statement]).map_err(|error| error.to_string())
        };
        for sql in [
            "TRUNCATE big",
            "-- all of it\ntruncate table big",
            "DO $$ BEGIN DELETE FROM big; END $$",
            "CALL purge()",
            "EXPLAIN ANALYZE DELETE FROM big",
            "WITH d AS (/* old */ DELETE FROM big RETURNING id) SELECT count(*) FROM d",
            "WITH d AS (WITH old AS (SELECT 1 AS id) DELETE FROM big USING old RETURNING 1) SELECT 1",
            "CREATE TABLE gone AS WITH d AS (-- (see 12)\nDELETE FROM big RETURNING id) SELECT 1",
            "WITH old AS (SELECT id FROM big) DELETE FROM big USING old WHERE big.id = old.id",
            "WITH d AS (DELETE FROM big RETURNING id) SELECT count(*) FROM d",
            "with d as materialized (\n  -- old ones\n  delete from big returning *)\ninsert into old select * from d",
        ] {
            assert_eq!(
                counted(sql),
                Err("max_affected_rows does not count what statement 0 changes".into()),
                "{sql}"
            );
        }
        for sql in [
            "DELETE FROM big WHERE id IN (SELECT id FROM old)",
            "WITH old AS (SELECT id FROM big) SELECT count(*) FROM old",
            "CREATE TABLE t (at timestamp with time zone, b int REFERENCES big ON DELETE CASCADE)",
            "INSERT INTO log(id) VALUES (1)",
            "CREATE INDEX by_name ON big (name)",
        ] {
            assert_eq!(counted(sql), Ok(()), "{sql}");
        }
    }

    #[test]
    fn a_change_stays_in_the_configured_file() {
        assert_eq!(
            check(&["attach 'other.sqlite3' AS o"], true, false),
            Err("statement 0 attaches another file; a change stays in the configured one".into())
        );
        let settings = ["PRAGMA defer_foreign_keys = 1", "SET search_path = app"];
        assert_eq!(check(&settings, false, false), Ok(()));
    }

    #[test]
    fn what_mysql_commits_by_itself_takes_a_commit() {
        for sql in [
            "CREATE TABLE b (id int)",
            "truncate a",
            "SET sql_mode = ''",
            "CALL purge()",
            "LOCK TABLES a WRITE",
        ] {
            assert_eq!(
                check(&[sql], false, true),
                Err(
                    "MySQL may commit statement 0 by itself, so --rollback could not undo it"
                        .into()
                ),
                "{sql}"
            );
            assert_eq!(check(&[sql], true, true), Ok(()), "{sql}");
            // PostgreSQL and SQLite roll it back, or refuse it themselves.
            assert_eq!(check(&[sql], false, false), Ok(()), "{sql}");
        }
        for sql in [
            "DELETE FROM a",
            "-- why\ninsert into a values (1)",
            "WITH b AS (SELECT 1) DELETE FROM a",
        ] {
            assert_eq!(check(&[sql], false, true), Ok(()), "{sql}");
        }
    }
}
