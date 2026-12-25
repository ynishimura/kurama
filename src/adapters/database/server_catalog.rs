//! The catalog PostgreSQL and MySQL answer from: schemas, tables and columns.
//!
//! Split from `server.rs` along the one seam that is really there. The rest of
//! that file is one connection's lifecycle -- connect, guard, prepare, read,
//! execute -- where the order is the meaning and `prepare` being in one place
//! is what a real server had to teach us. These four prepare a catalog query
//! there, which is what a stop is looked for in, and read rows back, and they
//! are what grows when an engine is added.
use super::rows;
use super::server::{ServerSession, Wire, driver_error};
use super::{Listing, Page};
use crate::adapters::config::DbEngine;
use crate::domain::types::CellValue;
use crate::domain::types::database::{DbError, DbResult, ServerError, StatementEnd};
use sqlx::mysql::MySqlRow;
use sqlx::postgres::PgRow;
use sqlx::{AssertSqlSafe, FromRow};

impl ServerSession {
    /// The schemas a caller may read; the engine's own are left out.
    pub async fn schemas(&mut self, page: &Page) -> Result<Listing, DbError> {
        let after = page.after.as_ref().map_or("", |(_, name)| name);
        let limit = page.limit.saturating_add(1);
        let sql = match self.access.database.engine {
            DbEngine::Postgresql => format!(
                "SELECT nspname FROM pg_namespace WHERE {} \
                 AND nspname > $1 ORDER BY nspname LIMIT {limit}",
                postgres_own_schemas("nspname", self.access.database.aurora_dsql)
            ),
            DbEngine::Mysql | DbEngine::Sqlite => format!(
                "SELECT schema_name FROM information_schema.schemata \
                 WHERE schema_name NOT IN ('mysql', 'performance_schema', 'sys', 'information_schema') \
                 AND schema_name > ? ORDER BY schema_name LIMIT {limit}"
            ),
        };
        let names: Vec<(String,)> = self.read_catalog(&sql, &[after]).await?;
        Ok(rows::paged(
            names,
            page.limit,
            &["schema"],
            |(name,)| vec![name.clone().into()],
            |(name,)| (name.clone(), name.clone()),
        ))
    }

    /// The tables and views of one schema, or of every readable schema.
    pub async fn tables(&mut self, schema: Option<&str>, page: &Page) -> Result<Listing, DbError> {
        let wanted = schema.unwrap_or_default();
        let (after_schema, after_name) = page
            .after
            .as_ref()
            .map_or(("", ""), |(schema, name)| (schema, name));
        let limit = page.limit.saturating_add(1);
        let found: Vec<(String, String, String)> = match self.access.database.engine {
            DbEngine::Postgresql => {
                let sql = format!(
                    "SELECT table_schema, table_name, table_type FROM information_schema.tables \
                     WHERE {} \
                     AND ($1 = '' OR table_schema = $1) \
                     AND (table_schema, table_name) > ($2, $3) \
                     ORDER BY table_schema, table_name LIMIT {limit}",
                    postgres_own_schemas("table_schema", self.access.database.aurora_dsql)
                );
                self.read_catalog(&sql, &[wanted, after_schema, after_name])
                    .await?
            }
            DbEngine::Mysql | DbEngine::Sqlite => {
                let sql = format!(
                    "SELECT table_schema, table_name, table_type FROM information_schema.tables \
                     WHERE table_schema NOT IN ('mysql', 'performance_schema', 'sys', 'information_schema') \
                     AND (? = '' OR table_schema = ?) \
                     AND (table_schema, table_name) > (?, ?) \
                     ORDER BY table_schema, table_name LIMIT {limit}"
                );
                self.read_catalog(&sql, &[wanted, wanted, after_schema, after_name])
                    .await?
            }
        };
        Ok(rows::paged(
            found,
            page.limit,
            &["schema", "name", "type"],
            |row| {
                vec![
                    row.0.clone().into(),
                    row.1.clone().into(),
                    row.2.clone().into(),
                ]
            },
            |row| (row.0.clone(), row.1.clone()),
        ))
    }

    /// One table's columns, with the key and the reference each one carries.
    pub async fn describe(
        &mut self,
        schema: Option<&str>,
        table: &str,
    ) -> Result<DbResult, DbError> {
        let engine = self.access.database.engine;
        let schema = schema.unwrap_or_default();
        // A catalog answer kurama reads itself is read completely.
        let (sql, params): (_, &[&str]) = match engine {
            DbEngine::Postgresql => (POSTGRES_COLUMNS, &[schema, table]),
            DbEngine::Mysql | DbEngine::Sqlite => (MYSQL_COLUMNS, &[schema, schema, table]),
        };
        let found: Vec<(String, String, String, String, String, String)> =
            self.read_catalog(sql, params).await?;
        if found.is_empty() {
            return Err(DbError::Rejected(ServerError::new(
                match engine {
                    DbEngine::Postgresql => "42P01",
                    DbEngine::Mysql | DbEngine::Sqlite => "42S02",
                },
                &format!("no such table: {table}"),
            )));
        }
        let rows = found
            .into_iter()
            .map(|(name, data_type, nullable, default, key, reference)| {
                vec![
                    name.into(),
                    data_type.into(),
                    (nullable == "YES").into(),
                    (default == "true").into(),
                    (key == "true").into(),
                    if reference.is_empty() {
                        CellValue::Null
                    } else {
                        reference.into()
                    },
                ]
            })
            .collect();
        Ok(rows::text_result(&super::DESCRIBE_COLUMNS, rows))
    }

    /// Every row of a statement kurama wrote, whose parameters are texts.
    async fn read_catalog<T>(&mut self, sql: &str, params: &[&str]) -> Result<Vec<T>, DbError>
    where
        T: Send + Unpin + for<'r> FromRow<'r, PgRow> + for<'r> FromRow<'r, MySqlRow>,
    {
        self.prepare(sql, params.len(), StatementEnd::NeverRan)
            .await?;
        let sql = AssertSqlSafe(sql.to_owned());
        let params = params.iter().map(|param| (*param).to_owned());
        let rows = match &mut self.wire {
            Wire::Postgres(connection) => {
                let query = sqlx::query_as::<sqlx::Postgres, T>(sql);
                let query = params.fold(query, |query, param| query.bind(param));
                query.fetch_all(&mut **connection).await
            }
            Wire::MySql(connection) => {
                let query = sqlx::query_as::<sqlx::MySql, T>(sql);
                let query = params.fold(query, |query, param| query.bind(param));
                query.fetch_all(&mut **connection).await
            }
        };
        rows.map_err(driver_error)
    }
}

/// The columns of one table, with the names a statement would find it by: a
/// table without a schema is the one of the search path.
///
/// It reads `pg_constraint` and not `information_schema`, which shows a key and
/// a default only to who owns the table, joins constraints by a name that two
/// tables may share, and has no materialized view.
const POSTGRES_COLUMNS: &str = "\
    SELECT a.attname::text, format_type(a.atttypid, NULL), \
           CASE WHEN a.attnotnull OR t.typnotnull THEN 'NO' ELSE 'YES' END, \
           (a.atthasdef AND a.attgenerated = '')::text, \
           EXISTS (SELECT 1 FROM pg_constraint k WHERE k.conrelid = c.oid \
                   AND k.contype = 'p' AND a.attnum = ANY (k.conkey))::text, \
           COALESCE(( \
             SELECT string_agg( \
                      CASE WHEN pg_table_is_visible(r.oid) THEN '' ELSE rn.nspname || '.' END \
                      || r.relname || '.' || ra.attname, ', ' ORDER BY f.conname) \
             FROM pg_constraint f \
             CROSS JOIN LATERAL unnest(f.conkey, f.confkey) AS pair(own, referenced) \
             JOIN pg_class r ON r.oid = f.confrelid \
             JOIN pg_namespace rn ON rn.oid = r.relnamespace \
             JOIN pg_attribute ra ON ra.attrelid = r.oid AND ra.attnum = pair.referenced \
             WHERE f.conrelid = c.oid AND f.contype = 'f' AND pair.own = a.attnum \
               AND NOT EXISTS (SELECT 1 FROM pg_constraint u \
                               WHERE u.oid = f.conparentid AND u.conrelid = f.conrelid)), '') \
    FROM pg_class c \
    JOIN pg_namespace n ON n.oid = c.relnamespace \
    JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped \
    JOIN pg_type t ON t.oid = a.atttypid \
    WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND c.relname = $2 \
      AND CASE WHEN $1 = '' THEN pg_table_is_visible(c.oid) ELSE n.nspname = $1 END \
    ORDER BY a.attnum";

/// The same of MySQL, where a table without a schema is one of the database of
/// the connection.
const MYSQL_COLUMNS: &str = "\
    SELECT c.column_name, c.data_type, c.is_nullable, \
           IF(c.column_default IS NULL, 'false', 'true'), \
           IF(c.column_key = 'PRI', 'true', 'false'), \
           COALESCE(( \
             SELECT GROUP_CONCAT( \
                      IF(k.referenced_table_schema = DATABASE(), '', \
                         CONCAT(k.referenced_table_schema, '.')), \
                      k.referenced_table_name, '.', k.referenced_column_name \
                      ORDER BY k.constraint_name SEPARATOR ', ') \
             FROM information_schema.key_column_usage k \
             WHERE k.table_schema = c.table_schema AND k.table_name = c.table_name \
               AND k.column_name = c.column_name AND k.referenced_table_name IS NOT NULL), '') \
    FROM information_schema.columns c \
    WHERE c.table_schema = IF(? = '', DATABASE(), ?) AND c.table_name = ? \
    ORDER BY c.ordinal_position";

/// The condition on `column` that leaves out the schemas the server keeps for
/// itself. Aurora DSQL adds `sys` (`sys.jobs`, `sys.iam_pg_role_mappings`); on
/// PostgreSQL a schema named `sys` is a user's.
fn postgres_own_schemas(column: &str, aurora_dsql: bool) -> String {
    let own = if aurora_dsql {
        "('information_schema', 'sys')"
    } else {
        "('information_schema')"
    };
    format!("{column} NOT LIKE 'pg\\_%' AND {column} NOT IN {own}")
}

#[cfg(test)]
mod tests {
    use super::postgres_own_schemas;

    #[test]
    fn aurora_dsql_keeps_its_sys_schema_out_of_the_catalog() {
        assert_eq!(
            postgres_own_schemas("nspname", true),
            "nspname NOT LIKE 'pg\\_%' AND nspname NOT IN ('information_schema', 'sys')"
        );
    }

    #[test]
    fn postgresql_lists_a_schema_named_sys() {
        assert_eq!(
            postgres_own_schemas("table_schema", false),
            "table_schema NOT LIKE 'pg\\_%' AND table_schema NOT IN ('information_schema')"
        );
    }
}
