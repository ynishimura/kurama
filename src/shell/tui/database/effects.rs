//! Table explorer effects: what the runtime does for the pure update.
//!
//! Nothing here derives `Debug`: an ask can carry the SQL a person typed,
//! and SQL is never logged.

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
}

impl DbAsk {
    /// How the screen names what is running.
    pub fn label(&self) -> String {
        match self {
            Self::Tables { .. } => "listing tables".to_owned(),
            Self::Describe { table, .. } => format!("reading the columns of {table}"),
            Self::Preview { table, .. } => format!("previewing {table}"),
            Self::Query { .. } => "running the statement".to_owned(),
        }
    }

    /// What the rows are of, for the title of their tab.
    pub fn source(&self) -> &str {
        match self {
            Self::Tables { .. } => "tables",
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
            Self::Tables { .. } => return vec!["--tables".to_owned()],
            Self::Describe { schema, table } => ("--describe", target(schema, table)),
            Self::Preview { schema, table } => ("--preview", target(schema, table)),
            Self::Query { sql } => ("--query", sql.clone()),
        };
        // A statement may open with a `--` comment, which alone would read
        // as another option.
        if value.starts_with('-') {
            vec![format!("{option}={value}")]
        } else {
            vec![option.to_owned(), value]
        }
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
}
