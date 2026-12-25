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
/// decided, change a file nobody configured, or change rows nobody counts
/// under a bound on them.
pub fn check_change(
    statements: &[DbStatement],
    commit: bool,
    is_mysql: bool,
    is_bounded: bool,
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
        // PostgreSQL counts what a CALL changes, and a TRUNCATE nobody.
        if is_bounded && (word == "TRUNCATE" || is_mysql && word == "CALL") {
            return Err(InvalidDb::Uncounted { index });
        }
        if is_mysql && !commit && !MYSQL_ROLLS_BACK.contains(&word.as_str()) {
            return Err(InvalidDb::CannotRollBack { index });
        }
    }
    Ok(())
}

/// The word a statement starts with; `None` where the databases could disagree
/// about what stands before it.
pub fn first_word(sql: &str) -> Option<&str> {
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
        check_change(&statements, commit, is_mysql, false).map_err(|error| error.to_string())
    }

    #[rstest::rstest]
    #[case("truncate a", true, true)]
    #[case("-- all of it\nTRUNCATE TABLE a", false, true)]
    #[case("CALL purge()", true, true)]
    // PostgreSQL counts what a procedure changes, and SQLite has none.
    #[case("CALL purge()", false, false)]
    #[case("DELETE FROM a", true, false)]
    fn a_bound_takes_no_statement_whose_rows_nobody_counts(
        #[case] sql: &str,
        #[case] is_mysql: bool,
        #[case] is_refused: bool,
    ) {
        let statements = [DbStatement {
            sql: sql.to_owned(),
            params: vec![],
        }];
        let bounded = check_change(&statements, true, is_mysql, true);
        let refused = matches!(bounded, Err(InvalidDb::Uncounted { index: 0 }));
        assert_eq!((refused, bounded.is_err()), (is_refused, is_refused));
        assert!(check_change(&statements, true, is_mysql, false).is_ok());
    }

    #[test]
    fn the_first_word_stands_after_blank_space_and_line_comments() {
        assert_eq!(first_word("-- why\n  explain(select 1)"), Some("explain"));
        assert_eq!(first_word("SHOW TABLES"), Some("SHOW"));
        assert_eq!(first_word("/* why */ SHOW TABLES"), None);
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
