//! Whether a call gives a server statement as many parameters as it has
//! placeholders, told from what the server says of the prepared statement.
//!
//! It is compared before anything is sent to run. The MySQL driver queues the
//! answer before it compares the numbers itself, and then waits for ever for
//! one the server never sends, with the locks of the earlier statements held.
use crate::adapters::config::DbEngine;
use crate::domain::types::database::{DbError, InvalidDb, ServerError};

/// `described` is the number of parameters the server names for the statement.
pub(super) fn check_count(
    engine: DbEngine,
    sql: &str,
    described: usize,
    given: usize,
) -> Result<(), InvalidDb> {
    let expected = match engine {
        DbEngine::Mysql | DbEngine::Sqlite => described,
        // PostgreSQL also names the ones that were declared and that the
        // statement does not use, and every given one was declared.
        DbEngine::Postgresql if described > given => described,
        DbEngine::Postgresql => given.min(highest_placeholder(sql)),
    };
    if expected == given {
        return Ok(());
    }
    Err(InvalidDb::ParameterCount {
        statement: None,
        expected,
        given,
    })
}

/// The refusal behind the server's own words, where they are about a
/// placeholder: a server knows no names of placeholders, so it calls one a
/// syntax error or a column.
pub(super) fn explain_refusal(
    engine: DbEngine,
    sql: &str,
    given: usize,
    error: DbError,
) -> DbError {
    let Some(server) = error.server() else {
        return error;
    };
    let unknown = InvalidDb::UnknownPlaceholder { statement: None };
    let count = |expected| InvalidDb::ParameterCount {
        statement: None,
        expected,
        given,
    };
    match engine {
        DbEngine::Mysql | DbEngine::Sqlite if is_unknown_to_mysql(server) => unknown.into(),
        DbEngine::Mysql | DbEngine::Sqlite => error,
        DbEngine::Postgresql => {
            let highest = highest_placeholder(sql);
            let is_named = server.code == "42601" && server.message.ends_with(r#"at or near ":""#);
            // Every given parameter is declared as text, so the one whose type
            // it cannot tell (42P18) was not given.
            if is_named {
                unknown.into()
            } else if (server.code == "42P18" && highest > given) || highest < given {
                count(highest).into()
            } else {
                error
            }
        }
    }
}

/// `:name`, and the `$1` of the other engines.
fn is_unknown_to_mysql(server: &ServerError) -> bool {
    let follows = |start: &str, first: fn(char) -> bool| {
        let rest = server.message.split_once(start).map(|(_, rest)| rest);
        rest.is_some_and(|rest| rest.starts_with(first))
    };
    match server.code.as_str() {
        // `::text` and `:=` are errors of their own.
        "42000" => follows("near ':", |c| c.is_alphanumeric() || c == '_'),
        "42S22" => follows("Unknown column '$", |c| c.is_ascii_digit()),
        _ => false,
    }
}

/// The highest N of any `$N` in the text. One inside a string or a comment
/// counts too, so the statement has at most this many placeholders.
fn highest_placeholder(sql: &str) -> usize {
    sql.split('$')
        .skip(1)
        .filter_map(|rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            rest[..end.unwrap_or(rest.len())].parse().ok()
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_the_highest_placeholder_is_read_from_the_text() {
        for (sql, highest) in [
            ("SELECT 1", 0),
            ("SELECT $1", 1),
            ("SELECT $2::int, $1, $10", 10),
            ("SELECT $$a$$, $x$ $2 $x$", 2),
            ("SELECT '日本 $3'", 3),
        ] {
            assert_eq!(highest_placeholder(sql), highest, "{sql}");
        }
    }

    /// What the real servers answered (`tests/real_db.rs`).
    #[test]
    fn db_a_server_that_does_not_know_a_placeholder_is_explained() {
        let refused = |code, message: &str| DbError::Rejected(ServerError::new(code, message));
        let explained = |engine, sql, error| explain_refusal(engine, sql, 1, error).to_string();
        let unknown = "a placeholder that cannot be bound";
        for (engine, sql, code, message, expected) in [
            (
                DbEngine::Postgresql,
                "SELECT :id",
                "42601",
                r#"syntax error at or near ":""#,
                unknown,
            ),
            (
                DbEngine::Postgresql,
                "SELECT $2 IS NULL",
                "42P18",
                "could not determine data type of parameter $2",
                "takes 2 and got 1",
            ),
            // `:=` is of the language, and so is what is not about a parameter.
            (
                DbEngine::Postgresql,
                "a := $1",
                "42601",
                r#"syntax error at or near ":=""#,
                "syntax error",
            ),
            (
                DbEngine::Mysql,
                "SELECT :id",
                "42000",
                "to use near ':id' at line 1",
                unknown,
            ),
            (
                DbEngine::Mysql,
                "SELECT @a ? := 1",
                "42000",
                "to use near ':= 1' at line 1",
                "to use near",
            ),
            (
                DbEngine::Mysql,
                "SELECT id::text FROM t",
                "42000",
                "to use near '::text FROM t' at line 1",
                "to use near",
            ),
            (
                DbEngine::Mysql,
                "SELECT $1",
                "42S22",
                "Unknown column '$1' in 'field list'",
                unknown,
            ),
            (
                DbEngine::Mysql,
                "SELECT ?, $a",
                "42S22",
                "Unknown column '$a' in 'field list'",
                "Unknown column",
            ),
        ] {
            let answer = explained(engine, sql, refused(code, message));
            assert!(answer.contains(expected), "{sql}: {answer}");
        }
    }
}
