//! Domain types (value objects)
//!
//! This module contains all domain value objects.
//! All types are validated at construction time, making invalid states unrepresentable.
//!
//! ## Design Principles
//!
//! - **Type Safety**: Invalid states cannot be constructed
//! - **Immutability**: Value objects are immutable by default
//! - **Pure Functions**: All methods are pure (no side effects)
//! - **Builder Pattern**: Fluent construction via `with_*()` methods

pub mod api_spec;
pub mod approval;
pub mod asked_ai;
pub mod audit;
pub mod auth_source;
pub mod base_url;
pub mod cell_value;
pub mod credentials;
pub mod database;
mod database_error;
mod database_output;
pub mod dataset;
mod dataset_error;
mod dataset_output;
mod db_user;
pub mod http;
pub mod json_shape;
pub mod limits;
pub mod not_kept;
pub mod oauth_client;
pub mod oauth_token;
pub mod output_format;
mod plain_name;
pub mod portal_role;
pub mod preset;
pub mod profile;
pub mod request_history;
pub mod s3_browse;
pub mod s3_object;
pub mod secret;
pub mod secret_ref;
pub mod secrets_source;
pub mod session_duration;
pub mod signing_keys;
mod sql_fault;
mod table_name;
pub mod timestamp;
pub mod token_source;

// Re-export types
pub use auth_source::{AuthKind, AuthSource, RequestAuth, SourceCredential, check_env_var};
pub use cell_value::CellValue;
pub use credentials::Credentials;
pub use db_user::DbUser;
pub use http::{ApiHeaders, HttpRequest};
pub use not_kept::NotKept;
pub use oauth_client::{
    DEFAULT_TOKEN_ENV_VAR, EndpointSource, GrantType, OAuthClientConfig, OAuthEndpoints,
};
pub use oauth_token::{OAuthToken, TokenBinding};
pub use output_format::OutputFormat;
pub use plain_name::{NameList, PlainName};
pub use profile::{Profile, ProfileAuth, SsoRole};
pub use secret::Secret;
pub use secret_ref::{AwsSecretRef, AwsSecretStore, SecretFailure, SecretRef};
pub use secrets_source::SecretsSourceConfig;
pub use session_duration::SessionDuration;
pub use signing_keys::{KeysLack, Remedy, SigningKeys, SsoLogin, SsoPortal};
pub use table_name::TableName;
pub use timestamp::{TimeDelta, Timestamp};
pub use token_source::{
    DEFAULT_TOKEN_HEADER, TokenPlacement, TokenSourceConfig, default_token_format,
};

pub mod cached_session;
pub use cached_session::CachedSession;
