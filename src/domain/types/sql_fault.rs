//! What is wrong with a SELECT over files and where: names and words, never
//! the text of the engine.
use super::plain_name::{NameList, PlainName};
use super::table_name::TableName;
use crate::domain::functions::close_names::closest_name;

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
#[error("{kind}{}{}{}", place(.at), listed(.kind, .known), guess(.kind))]
pub struct SqlFault {
    pub kind: SqlFaultKind,
    pub at: Option<SqlPosition>,
    /// The tables there are, or columns of the tables the statement reads.
    pub known: Option<NameList>,
}

/// `name` is absent when it is no plain one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SqlFaultKind {
    #[error("no {} here", named("column", .name))]
    UnknownColumn {
        name: Option<PlainName>,
        closest: Option<PlainName>,
    },
    /// Missing behind an alias, ambiguous or not grouped: the engine says only
    /// that it refuses the column there.
    #[error("the column {0} cannot be used here; check it with --describe")]
    RefusedColumn(PlainName),
    #[error("no {} in the sources", named("table", .name))]
    UnknownTable {
        name: Option<PlainName>,
        closest: Option<PlainName>,
    },
    #[error("syntax error in the statement")]
    Syntax,
    #[error("only one read-only SELECT runs here; a PIVOT in it must list its values with IN")]
    NotOneSelect,
    /// The engine refuses a type or a value, and tables that are read have columns
    /// whose SQLite values are of several types: a text is what they are here.
    #[error("the statement failed")]
    MixedTypes,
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

fn guess(kind: &SqlFaultKind) -> String {
    match kind {
        SqlFaultKind::UnknownColumn {
            closest: Some(name),
            ..
        }
        | SqlFaultKind::UnknownTable {
            closest: Some(name),
            ..
        } => format!("; did you mean {name}?"),
        SqlFaultKind::MixedTypes => "; TRY_CAST makes one a number".into(),
        _ => String::new(),
    }
}

fn place(at: &Option<SqlPosition>) -> String {
    let place = |at: &SqlPosition| format!(" (line {}, column {})", at.line, at.column);
    at.as_ref().map(place).unwrap_or_default()
}

fn listed(kind: &SqlFaultKind, known: &Option<NameList>) -> String {
    let what = match kind {
        SqlFaultKind::UnknownTable { .. } | SqlFaultKind::Syntax => "tables are",
        SqlFaultKind::MixedTypes => "columns with values of several types are read as text:",
        // A CTE, a subquery or an alias can have others where the fault is.
        _ => "tables read have",
    };
    let listed = |names: &NameList| format!("; the {what} {names}");
    known.as_ref().map(listed).unwrap_or_default()
}

impl SqlFault {
    pub fn unexplained() -> Self {
        Self {
            kind: SqlFaultKind::Unexplained,
            at: None,
            known: None,
        }
    }

    /// `table` is none of `tables`; `written` is how the statement names it.
    pub fn unknown_table(
        table: &str,
        written: Option<PlainName>,
        at: Option<SqlPosition>,
        tables: &[TableName],
    ) -> Self {
        let names: Vec<_> = tables.iter().map(TableName::to_string).collect();
        let closest = closest_name(table, names.iter().map(String::as_str));
        // The name of the SQLite file is what is left out most.
        let closest = tables.iter().zip(&names).find(|(known, name)| {
            known.name.eq_ignore_ascii_case(table) || Some(name.as_str()) == closest
        });
        Self {
            kind: SqlFaultKind::UnknownTable {
                name: written,
                closest: closest.and_then(|(known, _)| known.plain()),
            },
            at,
            known: NameList::of(tables.iter().map(TableName::plain)),
        }
    }

    /// The correction to make, when the tables read have a name for it.
    pub fn next_action(&self) -> Option<String> {
        match &self.kind {
            SqlFaultKind::UnknownColumn { closest, .. } => closest
                .as_ref()
                .map(|name| format!("Use the column {name}; --describe lists the columns.")),
            SqlFaultKind::UnknownTable { closest, .. } => closest
                .as_ref()
                .map(|name| format!("Read the table {name}; --tables lists the sources.")),
            SqlFaultKind::MixedTypes => Some(
                "Convert such a column with TRY_CAST, which makes NULL of what does not fit."
                    .into(),
            ),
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
    fn data_sql_fault_says_what_there_is_after_the_place() {
        let table = SqlFault::unknown_table(
            "ordrs",
            PlainName::of(&["main", "ordrs"]),
            SqlPosition::of("FROM main.ordrs", 5),
            &["data", "orders"].map(TableName::from),
        );
        assert_eq!(
            table.to_string(),
            "no table \"main\".\"ordrs\" in the sources (line 1, column 6); \
             the tables are \"data\", \"orders\"; did you mean \"orders\"?"
        );
        let column = SqlFault {
            kind: SqlFaultKind::RefusedColumn(PlainName::of(&["o", "x"]).unwrap()),
            at: None,
            known: NameList::of([PlainName::of(&["id"])]),
        };
        assert!(
            column
                .to_string()
                .ends_with("; the tables read have \"id\"")
        );
    }

    #[test]
    fn data_sql_fault_names_a_correction_only_for_a_close_name() {
        let correct = |closest| {
            let kind = SqlFaultKind::UnknownTable {
                name: None,
                closest,
            };
            SqlFault {
                kind,
                at: None,
                known: None,
            }
            .next_action()
        };
        assert_eq!(
            correct(PlainName::of(&["orders"])).unwrap(),
            "Read the table \"orders\"; --tables lists the sources."
        );
        assert_eq!(correct(None), None);
    }
}
