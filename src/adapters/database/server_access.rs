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
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

/// Where a connection goes and the name the server there has to prove. The two
/// are one name on a direct connection; a tunnel is what makes them differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerEndpoint {
    /// The configured host: what the certificate is verified against, and what
    /// is resolved when there is no `address`.
    pub server_name: String,
    /// The local end of a tunnel, connected to in place of `server_name`.
    pub address: Option<IpAddr>,
    pub port: u16,
}

impl ServerEndpoint {
    /// The endpoint of `database`, through the tunnel that listens on
    /// `tunnel_port` when there is one.
    pub fn of(database: &ServerDatabase, tunnel_port: Option<u16>) -> Self {
        Self {
            server_name: database.host.clone(),
            address: tunnel_port.map(|_| Ipv4Addr::LOCALHOST.into()),
            port: tunnel_port.unwrap_or(database.port),
        }
    }
}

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
    pub endpoint: ServerEndpoint,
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
        let mut options = PgConnectOptions::new()
            .host(&self.endpoint.server_name)
            .port(self.endpoint.port)
            .database(&database.database)
            .username(&self.username)
            .password(&self.password()?)
            .ssl_mode(match database.tls {
                DbTls::VerifyFull => PgSslMode::VerifyFull,
                DbTls::VerifyCa => PgSslMode::VerifyCa,
                DbTls::Disable => PgSslMode::Disable,
            })
            .disable_statement_logging();
        if let Some(address) = self.endpoint.address {
            options = options.hostaddr(address);
        }
        if let Some(ca) = &database.ca_file {
            options = options.ssl_root_cert(ca);
        }
        Ok(options)
    }

    fn mysql(&self) -> Result<MySqlConnectOptions, DbError> {
        let database = &self.database;
        let mut options = MySqlConnectOptions::new()
            .host(&self.endpoint.server_name)
            .port(self.endpoint.port)
            .database(&database.database)
            .username(&self.username)
            .password(&self.password()?)
            .ssl_mode(match database.tls {
                DbTls::VerifyFull => MySqlSslMode::VerifyIdentity,
                DbTls::VerifyCa => MySqlSslMode::VerifyCa,
                DbTls::Disable => MySqlSslMode::Disabled,
            })
            .enable_cleartext_plugin(takes_cleartext_token(&database.auth))
            .disable_statement_logging();
        if let Some(address) = self.endpoint.address {
            options = options
                .host(&address.to_string())
                .tls_sni_servername(&self.endpoint.server_name);
        }
        if let Some(ca) = &database.ca_file {
            options = options.ssl_ca(ca);
        }
        Ok(options)
    }

    pub(super) async fn connect(&self) -> Result<Wire, DbError> {
        let deadline = Duration::from_secs(self.database.connect_timeout_secs);
        let opened = match self.database.engine {
            DbEngine::Postgresql => {
                let options = self.postgres()?;
                tokio::time::timeout(deadline, options.connect())
                    .await
                    .map(|result| result.map(|c| Wire::Postgres(Box::new(c))))
            }
            DbEngine::Mysql => {
                let options = self.mysql()?;
                tokio::time::timeout(deadline, options.connect())
                    .await
                    .map(|result| result.map(|c| Wire::MySql(Box::new(c))))
            }
            DbEngine::Sqlite => return Err(InvalidDb::SqliteServerSettings.into()),
        };
        match opened {
            Ok(Ok(wire)) => Ok(wire),
            Ok(Err(error)) => Err(connect_error(self.database.engine, error)),
            Err(_) => Err(DbError::unreachable(format!(
                "no answer from {}:{} within {}s",
                self.database.host, self.database.port, self.database.connect_timeout_secs
            ))),
        }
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
    use crate::domain::types::SecretRef;
    use crate::domain::types::database::DbLimits;

    fn access(engine: DbEngine, tunnel_port: Option<u16>) -> ServerAccess {
        let database = ServerDatabase {
            engine,
            host: "db.example.com".into(),
            port: 5432,
            database: "app".into(),
            username: SecretRef::Literal("reader".into()),
            auth: DbAuth::Password(SecretRef::Literal("unused".into())),
            tls: DbTls::VerifyCa,
            ca_file: None,
            connect_timeout_secs: 1,
            allow_write: false,
            tunnel: None,
            limits: DbLimits::default(),
            aurora_dsql: false,
        };
        ServerAccess {
            endpoint: ServerEndpoint::of(&database, tunnel_port),
            database,
            username: "reader".into(),
            password: ServerPassword::Fixed("s3cret".into()),
        }
    }

    /// A tunnel changes the address and the port, never the name the
    /// certificate is verified against.
    #[test]
    fn db_server_endpoint_keeps_the_configured_name_through_a_tunnel() {
        assert_eq!(
            access(DbEngine::Postgresql, None).endpoint,
            ServerEndpoint {
                server_name: "db.example.com".into(),
                address: None,
                port: 5432,
            }
        );
        assert_eq!(
            access(DbEngine::Postgresql, Some(15432)).endpoint,
            ServerEndpoint {
                server_name: "db.example.com".into(),
                address: Some(IpAddr::from([127, 0, 0, 1])),
                port: 15432,
            }
        );
        let direct = access(DbEngine::Mysql, None).mysql().unwrap();
        assert_eq!(direct.get_host(), "db.example.com");
        assert_eq!(direct.get_port(), 5432);
    }

    /// The options go where the connection really goes -- a tunnel's local
    /// port -- with the database, the user, the password and the TLS mode
    /// the section names. What the certificate is verified against has no
    /// getter for MySQL: `db_tunnel_verifies_the_configured_host_name` sees it.
    #[test]
    fn db_server_connects_where_the_access_points_with_its_credentials() {
        let access = access(DbEngine::Mysql, Some(15432));
        assert_eq!(access.password().unwrap(), "s3cret");
        let mysql = access.mysql().unwrap();
        assert_eq!(mysql.get_host(), "127.0.0.1");
        assert_eq!(mysql.get_port(), 15432);
        assert_eq!(mysql.get_database(), Some("app"));
        assert_eq!(mysql.get_username(), "reader");
        assert!(matches!(mysql.get_ssl_mode(), MySqlSslMode::VerifyCa));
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
        let url = postgres.to_url_lossy();
        assert!(
            url.query_pairs()
                .any(|(name, value)| name == "hostaddr" && value == "127.0.0.1"),
            "{url}"
        );
        assert_eq!(postgres.get_port(), 15432);
        assert_eq!(postgres.get_database(), Some("app"));
        assert_eq!(postgres.get_username(), "reader");
        assert!(matches!(postgres.get_ssl_mode(), PgSslMode::VerifyCa));
    }
}
