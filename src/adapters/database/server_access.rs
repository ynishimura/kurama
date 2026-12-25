//! How one connection to a PostgreSQL or MySQL server opens: where it goes
//! and the name its certificate is verified against, the password or IAM token
//! it authenticates with, TLS, and what a refusal to connect is reported as.

use super::server::Wire;
use crate::adapters::aws::db_iam_token::TokenSigner;
use crate::adapters::config::{DbAuth, DbEngine, DbTls, ServerDatabase};
use crate::domain::types::Secret;
use crate::domain::types::database::{DbError, InvalidDb, ServerError};
use sqlx::ConnectOptions;
use sqlx::mysql::{MySqlConnectOptions, MySqlSslMode};
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use std::net::Ipv4Addr;
use std::time::Duration;

/// What a connection authenticates with. Neither derives `Debug`.
#[derive(Clone)]
pub enum ServerPassword {
    /// Read from its secret store before the connection was opened.
    Fixed(Secret),
    /// Signed when a connection opens, because a token lives fifteen minutes
    /// and the connection that stops a statement may open later than that.
    Iam(TokenSigner),
}

/// Everything one connection needs, including the secrets it was given. It
/// derives no `Debug`: the password is in it.
#[derive(Clone)]
pub struct ServerAccess {
    pub database: ServerDatabase,
    /// The local port of the tunnel this connection goes through. It changes
    /// where the connection goes, never the name the certificate is verified
    /// against, which is `database.host`.
    pub tunnel_port: Option<u16>,
    pub username: String,
    pub password: ServerPassword,
}

impl ServerAccess {
    /// The password this connection opens with.
    fn password(&self) -> Result<String, DbError> {
        match &self.password {
            ServerPassword::Fixed(password) => Ok(password.expose().to_owned()),
            ServerPassword::Iam(signer) => signer
                .token(crate::adapters::clock::now())
                .map_err(|detail| InvalidDb::IamTokenUnsignable(detail.into()).into()),
        }
    }

    fn postgres(&self) -> Result<PgConnectOptions, DbError> {
        let database = &self.database;
        let mut options = PgConnectOptions::new_without_pgpass()
            .host(&database.host)
            .port(self.tunnel_port.unwrap_or(database.port))
            .database(&database.database)
            .username(&self.username)
            .password(&self.password()?)
            .ssl_mode(match database.tls {
                DbTls::VerifyFull => PgSslMode::VerifyFull,
                DbTls::VerifyCa => PgSslMode::VerifyCa,
                DbTls::Disable => PgSslMode::Disable,
            })
            .disable_statement_logging();
        if self.tunnel_port.is_some() {
            options = options.hostaddr(Ipv4Addr::LOCALHOST);
        }
        if let Some(ca) = &database.ca_file {
            options = options.ssl_root_cert(ca);
        }
        Ok(options)
    }

    fn mysql(&self) -> Result<MySqlConnectOptions, DbError> {
        let database = &self.database;
        let mut options = MySqlConnectOptions::new()
            .host(&database.host)
            .port(self.tunnel_port.unwrap_or(database.port))
            .database(&database.database)
            .username(&self.username)
            .password(&self.password()?)
            .ssl_mode(match database.tls {
                DbTls::VerifyFull => MySqlSslMode::VerifyIdentity,
                DbTls::VerifyCa => MySqlSslMode::VerifyCa,
                DbTls::Disable => MySqlSslMode::Disabled,
            })
            .enable_cleartext_plugin(takes_cleartext_token(&database.auth))
            // The statement means what it means to any other client: the driver
            // would make `||` join texts, and NOW() the time of UTC.
            .pipes_as_concat(false)
            .no_engine_substitution(false)
            .timezone(None)
            .disable_statement_logging();
        if self.tunnel_port.is_some() {
            options = options
                .host(&Ipv4Addr::LOCALHOST.to_string())
                .tls_sni_servername(&database.host);
        }
        if let Some(ca) = &database.ca_file {
            options = options.ssl_ca(ca);
        }
        Ok(options)
    }

    pub(super) async fn connect(&self) -> Result<Wire, DbError> {
        let opened = match self.database.engine {
            DbEngine::Postgresql => {
                let options = self.postgres()?;
                self.within_connect_timeout(options.connect())
                    .await?
                    .map(|connection| Wire::Postgres(Box::new(connection)))
            }
            DbEngine::Mysql => {
                let options = self.mysql()?;
                self.within_connect_timeout(options.connect())
                    .await?
                    .map(|connection| Wire::MySql(Box::new(connection)))
            }
            DbEngine::Sqlite => return Err(InvalidDb::SqliteServerSettings.into()),
        };
        opened.map_err(|error| connect_error(self.database.engine, error))
    }

    /// The end of every wait that is not for a statement of the caller's: to
    /// connect, and for what kurama itself asks before and after one.
    pub(super) async fn within_connect_timeout<T>(
        &self,
        work: impl Future<Output = T>,
    ) -> Result<T, DbError> {
        let deadline = Duration::from_secs(self.database.connect_timeout_secs);
        tokio::time::timeout(deadline, work).await.map_err(|_| {
            DbError::unreachable(format!(
                "no answer from {}:{} within {}s",
                self.database.host, self.database.port, self.database.connect_timeout_secs
            ))
        })
    }
}

/// MySQL takes an IAM token through `mysql_clear_password` and nothing else.
/// The configuration refused IAM without TLS, so the token never crosses the
/// network in the clear; a password never needs the plugin, and a server that
/// asks for it is not given one.
pub(super) fn takes_cleartext_token(auth: &DbAuth) -> bool {
    match auth {
        DbAuth::Iam(_) => true,
        DbAuth::Password(_) => false,
    }
}

/// A failure to open the connection. Nothing was sent.
fn connect_error(engine: DbEngine, error: sqlx::Error) -> DbError {
    // The server answered and refused: credentials, database, or a
    // requirement the client did not meet.
    if let sqlx::Error::Database(database) = &error {
        return DbError::Rejected(ServerError::new(
            database
                .code()
                .map(|code| code.into_owned())
                .unwrap_or_default(),
            database.message(),
        ));
    }
    if let Some(mismatch) = find_name_mismatch(&error) {
        return DbError::CertificateName(mismatch.to_string().into());
    }
    // `Detail` is what cuts the driver's text to one bounded line.
    DbError::unreachable(format!("{} ({error})", engine.as_str()))
}

/// rustls refusing a certificate for its name alone: it checks who signed the
/// certificate first. Its text names the expected host and the presented ones.
fn find_name_mismatch(error: &sqlx::Error) -> Option<&rustls::CertificateError> {
    let sqlx::Error::Io(error) = error else {
        return None;
    };
    match error.get_ref()?.downcast_ref()? {
        rustls::Error::InvalidCertificate(
            mismatch @ rustls::CertificateError::NotValidForNameContext { .. },
        ) => Some(mismatch),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::database::DbLimits;
    use crate::domain::types::{DbUser, SecretRef};

    fn access(engine: DbEngine) -> ServerAccess {
        ServerAccess {
            database: ServerDatabase {
                engine,
                host: "db.example.com".into(),
                port: 5432,
                database: "app".into(),
                username: DbUser::Named("reader".into()),
                auth: DbAuth::Password(SecretRef::Keychain("unused".into())),
                tls: DbTls::VerifyCa,
                ca_file: None,
                connect_timeout_secs: 1,
                allow_write: false,
                tunnel: None,
                limits: DbLimits::default(),
                aurora_dsql: false,
            },
            tunnel_port: Some(15432),
            username: "reader".into(),
            password: ServerPassword::Fixed("s3cret".into()),
        }
    }

    /// The options go where the connection really goes -- a tunnel's local
    /// port -- with the database, the user, the password and the TLS mode
    /// the section names. The name MySQL verifies has no getter:
    /// `db_tunnel_verifies_the_configured_host_name` sees it.
    #[test]
    fn db_server_connects_where_the_access_points_with_its_credentials() {
        let access = access(DbEngine::Mysql);
        assert_eq!(access.password().unwrap(), "s3cret");
        let mysql = access.mysql().unwrap();
        assert_eq!(mysql.get_host(), "127.0.0.1");
        assert_eq!(mysql.get_port(), 15432);
        assert_eq!(mysql.get_database(), Some("app"));
        assert_eq!(mysql.get_username(), "reader");
        assert!(matches!(mysql.get_ssl_mode(), MySqlSslMode::VerifyCa));
        let direct = ServerAccess {
            tunnel_port: None,
            ..access.clone()
        }
        .mysql()
        .unwrap();
        assert_eq!(direct.get_host(), "db.example.com");
        assert_eq!(direct.get_port(), 5432);
        let postgres = ServerAccess {
            database: ServerDatabase {
                engine: DbEngine::Postgresql,
                ..access.database.clone()
            },
            ..access
        }
        .postgres()
        .unwrap();
        assert_eq!(postgres.get_host(), "db.example.com");
        assert_eq!(
            postgres
                .to_url_lossy()
                .query_pairs()
                .find(|(name, _)| name == "hostaddr")
                .map(|(_, address)| address.into_owned()),
            Some("127.0.0.1".into())
        );
        assert_eq!(postgres.get_port(), 15432);
        assert_eq!(postgres.get_database(), Some("app"));
        assert_eq!(postgres.get_username(), "reader");
        assert!(matches!(postgres.get_ssl_mode(), PgSslMode::VerifyCa));
    }
}
