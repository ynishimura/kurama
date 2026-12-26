//! The name a statement over files reads a table by.
use super::dataset::sql_identifier;
use super::plain_name::PlainName;
use std::fmt;

/// A file is a table of its own name. A table of a SQLite file is behind the name
/// of that file: `shop.customers`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableName {
    pub sqlite_file: Option<String>,
    pub name: String,
}

impl TableName {
    /// Of a table list, where `schema` is the name of a SQLite file or empty.
    pub fn listed(schema: &str, name: &str) -> Self {
        Self {
            sqlite_file: (!schema.is_empty()).then(|| schema.into()),
            name: name.into(),
        }
    }

    /// Whether a statement with this `schema`, empty where it has none, and this
    /// `name` reads the table. Names are compared as the engine does, which folds
    /// the case of ASCII letters only.
    pub fn is_written(&self, schema: &str, name: &str) -> bool {
        let of_schema = match &self.sqlite_file {
            Some(file) => schema.eq_ignore_ascii_case(file),
            None => schema.is_empty() || schema.eq_ignore_ascii_case("main"),
        };
        of_schema && name.eq_ignore_ascii_case(&self.name)
    }

    pub fn parts(&self) -> Vec<&str> {
        self.sqlite_file
            .iter()
            .chain([&self.name])
            .map(String::as_str)
            .collect()
    }

    /// The name in quotes, for a statement.
    pub fn sql(&self) -> String {
        let quoted: Vec<_> = self.parts().into_iter().map(sql_identifier).collect();
        quoted.join(".")
    }

    /// The name for a message, when it is one that a message can repeat.
    pub fn plain(&self) -> Option<PlainName> {
        PlainName::of(&self.parts())
    }
}

/// The table that a file is.
impl From<&str> for TableName {
    fn from(name: &str) -> Self {
        Self {
            sqlite_file: None,
            name: name.into(),
        }
    }
}

/// As `--tables` lists it and `--describe` takes it.
impl fmt::Display for TableName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.parts().join("."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(sqlite_file: &str, name: &str) -> TableName {
        TableName {
            sqlite_file: Some(sqlite_file.into()),
            name: name.into(),
        }
    }

    #[test]
    fn data_a_table_of_a_sqlite_file_is_read_only_behind_the_name_of_the_file() {
        let customers = table("shop", "customers");
        assert!(customers.is_written("Shop", "CUSTOMERS"));
        for (schema, name) in [("", "customers"), ("main", "customers"), ("shop", "orders")] {
            assert!(!customers.is_written(schema, name), "{schema}.{name}");
        }
        let events = TableName::from("events");
        assert!(events.is_written("", "Events") && events.is_written("main", "events"));
        assert!(!events.is_written("shop", "events"));
    }

    #[test]
    fn data_a_table_name_is_quoted_part_by_part() {
        let odd = table("shop-2026", "a\"b.c");
        assert_eq!(odd.sql(), r#""shop-2026"."a""b.c""#);
        assert_eq!(odd.to_string(), "shop-2026.a\"b.c");
        assert_eq!(odd.plain(), None);
        assert_eq!(TableName::from("events").sql(), r#""events""#);
    }
}
