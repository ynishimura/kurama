//! Pure domain functions
//!
//! This module contains pure functions for domain operations.
//! All functions are:
//! - Pure (no side effects)
//! - Deterministic (same input → same output)
//! - Referentially transparent
//!
//! ## Modules
//!
//! - `assume_role` - AssumeRole request building
//! - `federation` - AWS Console federation URL building
//! - `session` - Session name generation
//! - `export` - Environment export script generation
//! - `validation` - Validation helper functions
//! - `onepassword` - 1Password data processing
//! - `profile_status` - Session state and activity of a profile for `kurama status`
//! - `oauth` - PKCE, token requests and responses, discovery
//! - `auth_status` - Token state of an `[auth.*]` source for `kurama status`
//! - `close_names` - the known name a misspelled one is close to
//! - `agent_policy` - the `[agent]` rules a request of a run under an agent is held to
//! - `approval_question` - what a person is asked before an agent's call goes through
//! - `audit` - the audit log: a URL cut to its path, the SQL fingerprint, `--since` and the listing
//! - `api_body_fit` - the `--shape` / `--sample` cut of a printed `kurama api` body
//! - `api_pages` - the next page of `kurama api --pages` (Link header or cursor)
//! - `api_request` - TARGET parsing, URL resolution and output of `kurama api`
//! - `signing_target` - the SigV4 service and region of an `[api.*]` with `aws_profile`
//! - `start_url` - the start URL of an IAM Identity Center, as a person pastes it
//! - `openapi` - OpenAPI 3.x / Swagger 2.0 documents normalized into an `ApiSpec`
//! - `schema_alternatives` - the alternatives of `oneOf` / `anyOf` as one schema
//! - `schema_keywords` - what becomes of each keyword of a schema object
//! - `schema_merge` - schemas that all hold for one value, as one
//! - `discovery` - Google Discovery Documents normalized into an `ApiSpec`
//! - `graphql` - GraphQL introspection results normalized into an `ApiSpec`
//! - `skill_install` - where `agent install` puts each Agent Skill and whether it rewrites one
//! - `graphql_call` - a GraphQL root field, `-P` and `-d` as a query document request; the first error of an answer
//! - `operation_lookup` - find, search and suggest operations of an `ApiSpec`
//! - `operation_request` - an operation plus `-P` parameters and a body as a request
//! - `parameter_value` - the `-P` values of one parameter as the query or the text of the request
//! - `operation_command` - CLI command rendering for an OpenAPI operation
//! - `spec_output` - the `--ops` and `--describe` output
//! - `api_schema` - the `--schema` contract
//! - `api_skill` - the `--skill` Agent Skill
//! - `mcp` - the messages, tools and command lines of `kurama mcp`
//! - `mcp_access` - the sections `[mcp]` lets a client name, and its query limits
//! - `mcp_answer` - the fields of a tool's answer that reach the client
//! - `mcp_tools` - the tools it offers, and the check of a call's arguments
//! - `mcp_http` - what an HTTP request to `kurama mcp --listen` is answered with
//! - `ask_prompt` - what a person's question to an AI is copied with: the tables, or the shape of a response
//! - `pasted_answer` - the statement or the filter in an AI's answer
//! - `model_context` - how much of a prompt a model in Ollama has room for
//! - `cell_key` - the kind of a result column, and what orders and places its cells
//! - `declared_type` - what the name of a column's type says of its values
//! - `column_summary` - nulls, distinct values, smallest, largest and spread of each column of a result
//! - `result_chart` - which columns of a result a chart draws, and its bars or points
//! - `obsidian` - vault paths held to `[obsidian] allow_paths`, the Obsidian CLI argv and its answer shaped

pub mod agent_policy;
pub mod api_body_fit;
pub mod api_pages;
pub mod api_request;
pub mod api_schema;
pub mod api_skill;
pub mod approval_question;
pub mod ask_prompt;
pub mod assume_role;
pub mod audit;
pub mod auth_status;
pub mod close_names;
pub mod completion_candidates;
pub mod discovery;
pub mod error_mapping;
pub mod export;
pub mod federation;
pub mod found_file;
pub mod fuzzy_match;
pub mod graphql;
pub mod graphql_call;
pub mod jq_completion;
pub mod json_body;
pub mod mcp;
pub mod mcp_access;
pub mod mcp_answer;
pub mod mcp_http;
pub mod mcp_tools;
pub mod model_context;
pub mod oauth;
pub mod obsidian;
pub mod onepassword;
pub mod openapi;
mod openapi_schema;
mod openapi_servers;
pub mod operation_command;
pub mod operation_lookup;
pub mod operation_request;
pub mod parameter_value;
pub mod parquet_advice;
pub mod pasted_answer;
pub mod pasted_key;
pub mod preset_inputs;
pub mod preset_render;
pub mod profile_status;
pub mod s3_handoff;
pub mod s3_scan;
pub mod s3_text;
mod schema_alternatives;
mod schema_keywords;
mod schema_merge;
pub mod session;
pub mod signing_target;
pub mod skill_install;
pub mod source_readiness;
pub mod spec_output;
pub mod start_url;
pub mod step_functions;
pub mod terminal_text;
pub mod validation;

// Re-export commonly used functions
pub use assume_role::{AssumeRoleInput, build_assume_role_params};
pub use session::{SessionNameConfig, validate_session_name_template};

pub mod cell_key;
pub mod column_summary;
pub mod db_change;
pub mod declared_type;
pub mod form_body;
pub mod result_chart;
pub mod session_cache;
pub mod totp_window;
