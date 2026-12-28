//! Runtime verification scenarios: the real binary, a fake STS and
//! federation endpoint, a fake 1Password CLI, a fake browser and an isolated
//! HOME. See `tests/support/mod.rs`.
//!
//! Naming: `<feature>_<behavior>`; the `ucNN_` prefix on older scenarios
//! numbers use cases of the original product spec, which is not in this
//! repository. `cargo test --test scenarios <prefix>` runs one scenario;
//! `cargo test --test scenarios -- --list` is the scenario map. Each scenario writes
//! `target/agent/scenarios/<name>.json`. Scenarios that use the session
//! cache need `--features test-fakes` (`cargo xtask verify` passes it).

//! One file per feature; this list and `support` are all they share. The
//! cases declared under `tests/cases/` run from their own binary,
//! `tests/cases.rs`.

#[path = "../support/mod.rs"]
mod support;

mod agent_guide;
mod agent_policy;
mod api_client;
mod api_explorer;
mod ask_ai;
mod ask_directly;
mod audit;
mod cli_entry;
mod config;
mod connect_first;
mod database;
mod keychain_dialogs;
mod local_analytics;
mod mcp;
mod mfa_login;
mod oauth;
mod pasted_key;
mod pasted_key_login;
mod preset;
mod s3_explorer;
mod shell_integration;
mod sqlite_files;
mod sso_sign_in;
mod status;
mod tui;
mod tui_add_provider;
mod tui_connect_aws;
mod tui_home;
mod tui_terminal;
mod verification_harness;
