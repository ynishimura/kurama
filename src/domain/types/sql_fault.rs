//! What is wrong with a SELECT over files and where: names and words, never
//! the text of the engine.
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
#[error("{kind}{}", place(.at))]
pub struct SqlFault {
    pub kind: SqlFaultKind,
    pub at: Option<SqlPosition>,
}

/// `name` is absent when it is no plain one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SqlFaultKind {
    #[error("no {} here{}", named("column", .name), guess(.closest))]
    UnknownColumn {
        name: Option<PlainName>,
        closest: Option<PlainName>,
    },
    /// Missing behind an alias, ambiguous or not grouped: the engine says only
    /// that it refuses the column there.
    #[error("the column {0} cannot be used here; check it with --describe")]
    RefusedColumn(PlainName),
    #[error("no {} in the sources{}", named("table", .name), guess(.closest))]
    UnknownTable {
        name: Option<PlainName>,
        closest: Option<PlainName>,
    },
    #[error("syntax error in the statement")]
    Syntax,
    #[error("only one read-only SELECT runs here; a PIVOT in it must list its values with IN")]
    NotOneSelect,
    /// The engine gave a reason kurama does not read.
    #[error("SQL must be one read-only SELECT; check syntax and column names with --describe")]
    Unexplained,
}

fn named(what: &str, name: &Option<PlainName>) -> String {
    match name {
        Some(name) => format!("{what} {name}"),
        None => format!("such {what}"),
    }
}

fn guess(closest: &Option<PlainName>) -> String {
    let guess = |name| format!("; did you mean {name}?");
    closest.as_ref().map(guess).unwrap_or_default()
}

fn place(at: &Option<SqlPosition>) -> String {
    let place = |at: &SqlPosition| format!(" (line {}, column {})", at.line, at.column);
    at.as_ref().map(place).unwrap_or_default()
}

/// A name a message can repeat: letters of any script, digits, `_`, `-` and
/// spaces. Any other one can be a signed URL, or change how the message reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlainName(String);

impl PlainName {
    /// `parts` are a table and its column, for example.
    pub fn of(parts: &[&str]) -> Option<Self> {
        let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ');
        let name = parts.join(".");
        (parts.iter().all(|part| part.chars().all(plain)) && name.chars().count() <= 64)
            .then_some(Self(name))
    }
}

impl fmt::Display for PlainName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0)
    }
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
            SqlFaultKind::UnknownColumn { closest, .. } => closest
                .as_ref()
                .map(|name| format!("Use the column {name}; --describe lists the columns.")),
            SqlFaultKind::UnknownTable { closest, .. } => closest
                .as_ref()
                .map(|name| format!("Read the table {name}; --tables lists the sources.")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn data_sql_fault_repeats_plain_names_only() {
        let shown = |parts: &[&str]| PlainName::of(parts).map(|name| name.to_string());
        for name in ["amount", "net-amount 2026", "売上_合計", "Größe", "العدد"] {
            assert_eq!(shown(&[name]), Some(format!("\"{name}\"")));
        }
        assert_eq!(shown(&["o", "id"]).as_deref(), Some("\"o.id\""));
        assert!(shown(&["x".repeat(64).as_str()]).is_some());
        for name in [
            "https://user:PW@host/x",
            "s3://b/k?X-Amz-Signature=0a",
            "a\nb",
            "a\u{1b}[31mb",
            "a\u{202e}b",
            "a\"b",
            "a'b",
            "o.id",
            "x".repeat(65).as_str(),
        ] {
            assert_eq!(shown(&["o", name]), None, "{name:?}");
        }
    }

    #[test]
    fn data_sql_fault_names_a_correction_only_for_a_close_name() {
        let correct = |closest| {
            let kind = SqlFaultKind::UnknownTable {
                name: None,
                closest,
            };
            SqlFault { kind, at: None }.next_action()
        };
        assert_eq!(
            correct(PlainName::of(&["orders"])).unwrap(),
            "Read the table \"orders\"; --tables lists the sources."
        );
        assert_eq!(correct(None), None);
    }
}
