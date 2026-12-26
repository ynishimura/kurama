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

/// The names of the token variables that this shell got from kurama.
pub fn exported_token_vars() -> Option<String> {
    std::env::var(ACTIVE_AUTH_ENV_VAR).ok()
}

pub fn run() -> Result<()> {
    let token_vars = token_managed_vars(exported_token_vars().as_deref());
    output_shell_script(&generate_unset_script(&token_vars))?;
    progress!("# Cleared the exported variables (AWS_*, KURAMA_AWS, token variables, KURAMA_AUTH)");
    Ok(())
}
