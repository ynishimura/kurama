//! The names a SQLite file has, added to its refusal of one that it does not.
use crate::domain::types::database::{DbError, DbOperation, ServerError};
use crate::domain::types::{NameList, PlainName};
use sqlx::sqlite::SqliteConnection;

/// `refused` with the tables there are when one is missing, and with the
/// columns of `table`, a schema and a name, when one of a preview is. SQLite
/// does not say which table of any other statement misses a column.
pub async fn list_names(
    connection: &mut SqliteConnection,
    refused: DbError,
    table: Option<(&str, &str)>,
) -> DbError {
    let DbError::Rejected(server) = &refused else {
        return refused;
    };
    let (what, names) = match (server.next_operation(), table) {
        (Some(DbOperation::Tables), _) => (
            "tables",
            sqlx::query_scalar(
                "SELECT name FROM sqlite_schema WHERE type IN ('table', 'view') \
                 AND name NOT LIKE 'sqlite@_%' ESCAPE '@' ORDER BY name",
            ),
        ),
        (Some(DbOperation::Describe), Some((schema, table))) => (
            "columns",
            sqlx::query_scalar(
                "SELECT name FROM pragma_table_xinfo(?1, ?2) WHERE hidden <> 1 ORDER BY cid",
            )
            .bind(table)
            .bind(schema),
        ),
        _ => return refused,
    };
    let names: Vec<String> = names.fetch_all(connection).await.unwrap_or_default();
    match NameList::of(names.iter().map(|name| PlainName::of(&[name]))) {
        Some(names) => DbError::Rejected(ServerError::new(
            server.code.clone(),
            &format!("{}; the {what} are {names}", server.message),
        )),
        None => refused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{ConnectOptions, Connection};

    #[tokio::test]
    async fn db_sqlite_lists_the_names_only_for_a_name_that_is_missing() {
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .in_memory(true)
            .connect()
            .await
            .expect("an in-memory database");
        sqlx::raw_sql("CREATE TABLE b (id, note); CREATE VIEW a AS SELECT id FROM b")
            .execute(&mut connection)
            .await
            .expect("a table and a view");
        let b = Some(("main", "b"));
        for (message, table, listed) in [
            ("no such table: x", None, "; the tables are \"a\", \"b\""),
            ("no such column: x", b, "; the columns are \"id\", \"note\""),
            ("no such column: x", None, ""),
            ("near \"FORM\": syntax error", b, ""),
        ] {
            let refused = DbError::Rejected(ServerError::new("1", message));
            let error = list_names(&mut connection, refused, table).await;
            let expected = format!("the database rejected the statement (1): {message}{listed}");
            assert_eq!(error.to_string(), expected);
        }
        connection.close().await.expect("a clean close");
    }
}
