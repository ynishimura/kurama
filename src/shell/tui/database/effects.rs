//! Table explorer effects: what the runtime does for the pure update.
//!
//! Nothing here derives `Debug`: an ask can carry the SQL a person typed,
//! and SQL is never logged.

use crate::domain::functions::operation_command::option_words;
use crate::shell::tui::ask_box::AskEffect;

/// One request to the task that reads the tables. At most one runs.
#[derive(Clone, PartialEq, Eq)]
pub enum DbAsk {
    /// The next page of tables and views, after the `(schema, name)` the
    /// previous page ended on.
    Tables { after: Option<(String, String)> },
    /// The columns of one table.
    Describe { schema: String, table: String },
    /// The first rows of one table.
    Preview { schema: String, table: String },
    /// The statement a person typed.
    Query { sql: String },
    /// The columns of each of these `(schema, name)`, for a question to an AI.
    Columns { tables: Vec<(String, String)> },
}

impl DbAsk {
    /// How the screen names what is running.
    pub fn label(&self) -> String {
        match self {
            Self::Tables { .. } => "listing tables".to_owned(),
            Self::Describe { table, .. } => format!("reading the columns of {table}"),
            Self::Preview { table, .. } => format!("previewing {table}"),
            Self::Query { .. } => "running the statement".to_owned(),
            Self::Columns { tables } => match tables.as_slice() {
                [_] => "reading the columns of 1 table".to_owned(),
                tables => format!("reading the columns of {} tables", tables.len()),
            },
        }
    }

    /// What the rows are of, for the title of their tab.
    pub fn source(&self) -> &str {
        match self {
            Self::Tables { .. } | Self::Columns { .. } => "tables",
            Self::Describe { table, .. } | Self::Preview { table, .. } => table,
            Self::Query { .. } => "query",
        }
    }

    /// The options `kurama db` and `kurama data` run the same request with.
    pub fn options(&self) -> Vec<String> {
        let target = |schema: &str, table: &str| match schema {
            "" => table.to_owned(),
            schema => format!("{schema}.{table}"),
        };
        let (option, value) = match self {
            Self::Tables { .. } | Self::Columns { .. } => return vec!["--tables".to_owned()],
            Self::Describe { schema, table } => ("--describe", target(schema, table)),
            Self::Preview { schema, table } => ("--preview", target(schema, table)),
            Self::Query { sql } => ("--query", sql.clone()),
        };
        option_words(option, value)
    }
}

pub enum DbEffect {
    /// Send the request to the task that reads the tables.
    Ask(DbAsk),
    /// Stop the running statement (`Esc`).
    Stop,
    CopyToClipboard {
        text: String,
    },
    /// Open `$EDITOR` on the SQL, as a `.sql` file.
    EditSql {
        text: String,
    },
    /// Of the box of a question.
    Ai(AskEffect),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_tui_each_request_is_the_option_that_repeats_it() {
        let table = |schema: &str| (schema.to_owned(), "orders".to_owned());
        let (schema, name) = table("sales");
        let describe = DbAsk::Describe {
            schema,
            table: name,
        };
        assert_eq!(describe.options(), ["--describe", "sales.orders"]);
        // A file has no schema.
        let (schema, name) = table("");
        let preview = DbAsk::Preview {
            schema,
            table: name,
        };
        assert_eq!(preview.options(), ["--preview", "orders"]);
        let after = Some(table("sales"));
        assert_eq!(DbAsk::Tables { after }.options(), ["--tables"]);
        let query = |sql: &str| DbAsk::Query { sql: sql.into() }.options();
        assert_eq!(query("SELECT 1"), ["--query", "SELECT 1"]);
        assert_eq!(query("-- all\nSELECT 1"), ["--query=-- all\nSELECT 1"]);
    }
}
