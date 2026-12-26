//! Adapters layer (Imperative Shell)
//!
//! This module provides concrete implementations of ports.
//! All side effects (I/O, network, etc.) are contained here.
//!
//! ## Modules
//!
//! - `aws/` - AWS SDK adapters (STS, Federation)
//! - `auth/` - Authentication adapters (1Password)
//! - `config/` - Configuration loaders
//! - `profile/` - Profile management
//! - `env_script` - Export script hand-off to the shell wrapper
//! - `credential_store/` - the store this run keeps sessions, tokens and pasted keys in, or why none
//! - `session_cache/` - MFA session cache, in that store
//! - `token_store/` - OAuth token store, in that store
//! - `pasted_keys` - the keys a person pasted, in that store
//! - `keychain` - the entries of the macOS keychain
//! - `kernel_keyring` - the entries of the keyring the Linux kernel holds for a user
//! - `secret_service` - the entries of a Linux desktop keyring
//! - `http` - the reqwest HTTP client
//! - `oauth/` - the loopback listener of the authorization code grant
//! - `profile_lock` - per-profile lock across processes
//! - `browser` - open a URL
//! - `ask_ai/` - the AIs on this computer that a screen can ask: Ollama, Claude Code, Codex
//! - `device_owner` - ask the person at this Mac, with Touch ID or the login password
//! - `jq` - jq filters through jaq
//! - `jq_process` - each filter in a process of its own
//! - `sigv4` - SigV4 request signing on aws-sigv4
//! - `secret_resolver` - op://, aws-*:// and keychain:// references resolved to their values
//! - `openapi` - OpenAPI documents (JSON / YAML) and their cache
//! - `mcp_http` - the HTTP listener of `kurama mcp --listen`
//! - `own_command` - kurama run again as a child, for `kurama mcp`, and the Obsidian CLI
//! - `obsidian_cli` - the official Obsidian CLI, for `kurama obsidian`
//! - `clipboard` - copy text to the clipboard
//! - `edited_file` - a settings file read, edited and replaced whole
//! - `editor` - edit a text in `$EDITOR`
//! - `request_history` - the explorer's request history file

pub mod ask_ai;
pub mod audit_log;
pub mod auth;
pub mod aws;
pub mod browser;
pub mod clipboard;
pub mod clock;
pub mod closing;
pub mod completion;
pub mod completion_protocol;
pub mod config;
pub mod credential_store;
pub mod data_inputs;
pub mod database;
pub mod device_owner;
#[cfg(feature = "analytics")]
pub mod duckdb;
pub mod edited_file;
pub mod editor;
pub mod env_script;
pub mod error;
pub mod http;
pub mod jq;
pub mod jq_process;
pub mod kernel_keyring;
pub mod keychain;
pub mod mcp_http;
pub mod oauth;
pub mod obsidian_cli;
pub mod openapi;
pub mod output_file;
pub mod own_command;
pub mod pasted_keys;
#[cfg(feature = "test-fakes")]
pub mod person_stand_in;
pub mod profile;
pub mod profile_lock;
pub mod program_path;
pub mod request_history;
pub mod secret_resolver;
mod secret_service;
pub mod sigv4;
pub mod token_store;
pub mod utils;
pub mod working_directory;

// Re-export commonly used types

pub mod session_cache;
