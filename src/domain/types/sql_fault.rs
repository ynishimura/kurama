//! What is wrong with a SELECT over files and where: names and words, never
//! the text of the engine.
use super::dataset::sql_identifier;
use std::fmt;

/// A place in a statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SqlPosition {
    /// In bytes, for a cursor.
    pub offset: usize,
    /// Counted from 1, as a person does; `column` in characters.
    pub line: usize,
    pub column: usize,
}

impl SqlPosition {
    /// `None` when `offset` is no place in `sql`: the engine writes the
    /// largest number for a place it does not know.
    pub fn of(sql: &str, offset: usize) -> Option<Self> {
        let before = sql.get(..offset)?;
        let last_line = before.rsplit('\n').next().unwrap_or_default();
        Some(Self {
            offset,
            line: before.matches('\n').count() + 1,
            column: last_line.chars().count() + 1,
        })
    }
}

/// Why a statement did not run, found before a row was read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub struct SqlFault {
    pub kind: SqlFaultKind,
    pub at: Option<SqlPosition>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SqlFaultKind {
    UnknownColumn {
        name: String,
        closest: Option<String>,
    },
    /// The column is one of `source`, which this place cannot read.
    ColumnElsewhere {
        name: String,
        source: String,
    },
    /// `name` is absent for a table written as a literal, which can be a
    /// signed URL.
    UnknownTable {
        name: Option<String>,
        closest: Option<String>,
    },
    /// `near` is a word of the statement, absent for a literal: it can be a
    /// secret.
    Syntax {
        near: Option<String>,
    },
    NotSelect,
    /// The engine gave a reason kurama does not read.
    Unexplained,
}

impl SqlFault {
    pub fn unexplained() -> Self {
        Self {
            kind: SqlFaultKind::Unexplained,
            at: None,
        }
    }

    /// The correction to make, when the sources have a name for it.
    pub fn next_action(&self) -> Option<String> {
        match &self.kind {
            SqlFaultKind::UnknownColumn {
                name,
                closest: Some(closest),
            } => Some(format!(
                "Use the column {} instead of {}; --describe lists the columns.",
                shown(closest),
                shown(name)
            )),
            SqlFaultKind::ColumnElsewhere { name, source } => Some(format!(
                "Read {} from the source {}; --describe lists the columns.",
                shown(name),
                shown(source)
            )),
            SqlFaultKind::UnknownTable {
                closest: Some(closest),
                ..
            } => Some(format!(
                "Read the table {}; --tables lists the sources.",
                shown(closest)
            )),
            _ => None,
        }
    }
}

impl fmt::Display for SqlFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let closest = match &self.kind {
            SqlFaultKind::UnknownColumn { name, closest } => {
                write!(f, "no column {} in the sources", shown(name))?;
                closest.as_ref()
            }
            SqlFaultKind::ColumnElsewhere { name, source } => {
                let (name, source) = (shown(name), shown(source));
                write!(f, "no column {name} here; the source {source} has one")?;
                None
            }
            SqlFaultKind::UnknownTable { name, closest } => {
                match name {
                    Some(name) => write!(f, "no table {} in the sources", shown(name))?,
                    None => f.write_str("no such table in the sources")?,
                }
                closest.as_ref()
            }
            SqlFaultKind::Syntax { near } => {
                match near {
                    Some(word) => write!(f, "syntax error near {}", shown(word))?,
                    None => f.write_str("syntax error in the statement")?,
                }
                None
            }
            SqlFaultKind::NotSelect => {
                f.write_str("the statement is not a SELECT; only one read-only SELECT runs here")?;
                None
            }
            SqlFaultKind::Unexplained => {
                f.write_str(
                    "SQL must be one read-only SELECT; check syntax and column names with --describe",
                )?;
                None
            }
        };
        if let Some(closest) = closest {
            write!(f, "; did you mean {}?", shown(closest))?;
        }
        if let Some(at) = self.at {
            write!(f, " (line {}, column {})", at.line, at.column)?;
        }
        Ok(())
    }
}

/// A name as SQL quotes it, on one line: a header of a file can hold any
/// character.
fn shown(name: &str) -> String {
    sql_identifier(name).replace(char::is_control, " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(kind: SqlFaultKind, sql: &str, offset: usize) -> String {
        let at = SqlPosition::of(sql, offset);
        SqlFault { kind, at }.to_string()
    }

    #[test]
    fn data_sql_position_counts_characters_over_lines() {
        let sql = "SELECT 1,\n  '日本語', amout FROM orders";
        let at = SqlPosition::of(sql, sql.find("amout").unwrap()).unwrap();
        assert_eq!((at.line, at.column), (2, 10));
        assert_eq!(&sql[at.offset..][..5], "amout");
        let first = SqlPosition::of(sql, 0).unwrap();
        assert_eq!((first.line, first.column), (1, 1));
        // A statement that ends too early is wrong after its last character.
        assert_eq!(SqlPosition::of("SELECT\n", 7).unwrap().line, 2);
        assert_eq!(SqlPosition::of(sql, u64::MAX as usize), None);
    }

    #[test]
    fn data_sql_fault_says_the_name_the_closest_one_and_the_place() {
        let unknown = |closest: Option<&str>| SqlFaultKind::UnknownColumn {
            name: "amout".into(),
            closest: closest.map(Into::into),
        };
        assert_eq!(
            message(unknown(Some("amount")), "SELECT o.x, amout", 12),
            "no column \"amout\" in the sources; did you mean \"amount\"? (line 1, column 13)"
        );
        assert_eq!(
            message(unknown(None), "SELECT amout", usize::MAX),
            "no column \"amout\" in the sources"
        );
        let table = |name: Option<&str>| SqlFaultKind::UnknownTable {
            name: name.map(Into::into),
            closest: Some("orders".into()),
        };
        assert_eq!(
            message(table(Some("ordrs")), "FROM ordrs", 5),
            "no table \"ordrs\" in the sources; did you mean \"orders\"? (line 1, column 6)"
        );
        assert_eq!(
            message(table(None), "FROM 's3://b/k'", 5),
            "no such table in the sources; did you mean \"orders\"? (line 1, column 6)"
        );
    }

    #[test]
    fn data_sql_fault_keeps_a_name_from_a_file_on_one_line() {
        let fault = SqlFault {
            kind: SqlFaultKind::UnknownColumn {
                name: "a\"b".into(),
                closest: Some("a\r\n\u{1b}[31mb".into()),
            },
            at: None,
        };
        assert_eq!(
            fault.to_string(),
            "no column \"a\"\"b\" in the sources; did you mean \"a   [31mb\"?"
        );
        assert_eq!(
            fault.next_action().unwrap(),
            "Use the column \"a   [31mb\" instead of \"a\"\"b\"; --describe lists the columns."
        );
    }

    #[test]
    fn data_sql_fault_names_no_action_without_a_name_to_use() {
        for kind in [
            SqlFaultKind::Syntax { near: None },
            SqlFaultKind::NotSelect,
            SqlFaultKind::Unexplained,
        ] {
            assert_eq!(SqlFault { kind, at: None }.next_action(), None);
        }
    }
}
