//! `kurama unset`: print `unset` lines for every variable `kurama env` exports.
//!
//! The AWS variables are fixed, and the shell's `KURAMA_AUTH_VAR` names those of
//! an `[auth.*]` source. The configuration is not read: it may have changed since
//! `env` ran, or not load, and the credentials have to go all the same.

use anyhow::Result;

use crate::adapters::env_script::output_shell_script;
use crate::console::progress;
use crate::domain::functions::export::{
    ACTIVE_AUTH_ENV_VAR, generate_unset_script, token_managed_vars,
};

/// The token variables that `env` exported into this shell, and what records
/// them.
pub fn exported_token_vars() -> Vec<String> {
    token_managed_vars(std::env::var(ACTIVE_AUTH_ENV_VAR).ok().as_deref())
}

pub fn run() -> Result<()> {
    output_shell_script(&generate_unset_script(&exported_token_vars()))?;
    progress!("# Cleared the exported variables (AWS_*, KURAMA_AWS, token variables, KURAMA_AUTH)");
    Ok(())
}
