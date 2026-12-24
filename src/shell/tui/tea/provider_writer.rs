//! What the dialog that connects a provider asks of config.toml, with the
//! functions of `kurama preset setup`: the plan of the answers so far, checked
//! with the whole file, and the save of the sections it showed. The plan
//! writes nothing, reads no secret and starts no program.

use anyhow::Result;

use super::add_provider::{Asked, PlannedProvider, literal_refusal};
use crate::adapters::auth::op_cli::is_installed;
use crate::adapters::config::Config;
use crate::adapters::config::input::InputError;
use crate::adapters::config::writer::{ConfigFile, Validated};
use crate::adapters::error::CoreError;
use crate::domain::functions::preset_render::{
    ANY_VAULT, AuthAction, PresetError, PresetPlan, PresetRequest, item_name,
};
use crate::domain::types::preset::{Preset, ReferenceInput};
use crate::shell::cli::commands::preset::{check_plan, plan_against_file};
use crate::shell::tui::failure::describe;

/// The first step where the secret is in 1Password and `op` is not there.
const INSTALL_OP: &str = "install the 1Password CLI:\nhttps://developer.1password.com/docs/cli";

/// Sections that passed every check, and the file they passed them with.
pub struct CheckedSections {
    file: ConfigFile,
    validated: Validated,
    /// What the person has to do before the sections work.
    pub first_step: Option<&'static str>,
}

impl CheckedSections {
    /// Write them, unless the file changed since they were shown; the
    /// configuration with them.
    pub async fn save(self) -> Result<Config> {
        self.file.save(self.validated)?;
        Config::load().await
    }
}

/// What `request` leads to, and the sections of a preview to save.
pub async fn plan_provider(
    preset: &'static Preset,
    request: &PresetRequest,
    config: &Config,
    aws_profile: Option<&str>,
) -> (PlannedProvider, Option<CheckedSections>) {
    match plan(preset, request, config, aws_profile).await {
        Ok(planned) => planned,
        Err(error) => {
            let refusal = refused_answer(preset, &error);
            let planned = refusal.unwrap_or_else(|| PlannedProvider::Failed(describe(&error)));
            (planned, None)
        }
    }
}

async fn plan(
    preset: &'static Preset,
    request: &PresetRequest,
    config: &Config,
    aws_profile: Option<&str>,
) -> Result<(PlannedProvider, Option<CheckedSections>)> {
    let (file, plan) = plan_against_file(preset.id, request)?;
    let mut texts = Vec::new();
    // Said once, before the first answer: over a question or the preview.
    if request.inputs.is_empty() {
        texts.extend(plan.at_provider.iter().cloned());
    }
    if let Err(PresetError::MissingInputs { keys, .. }) = &plan.fragment {
        let input = preset
            .input(&keys[0])
            .expect("a missing input is a declared one");
        if let Some(secret) = &input.secret {
            texts.extend(secret_help(&plan, secret, config, aws_profile));
        }
        let help = lines_of(&texts);
        return Ok((PlannedProvider::Asks { input, help }, None));
    }
    let checked = check_plan(&file, &plan).await?;
    let validated = checked.validated;
    if plan.auth_action == AuthAction::Reuse {
        let name = &plan.auth;
        texts.insert(
            0,
            format!("It signs in with the [auth.{name}] this file already has."),
        );
    }
    texts.extend(validated.warnings.iter().cloned());
    texts.push(format!("Ctrl-S writes this to {}:", file.path().display()));
    if !checked.changes.is_empty() {
        texts.push(checked.changes.join("\n"));
    }
    let fragment = plan.fragment?;
    let needs_op = fragment.contains("\"op://") && !is_installed(&config.onepassword.cli_path);
    texts.push(fragment);
    let sections = CheckedSections {
        file,
        validated,
        first_step: needs_op.then_some(INSTALL_OP),
    };
    Ok((PlannedProvider::Previews(lines_of(&texts)), Some(sections)))
}

/// The lines of `texts`, a blank one between two of them.
fn lines_of(texts: &[String]) -> Vec<String> {
    texts.join("\n\n").lines().map(str::to_owned).collect()
}

/// How to keep `secret` where kurama reads it on this machine.
fn secret_help(
    plan: &PresetPlan,
    secret: &ReferenceInput,
    config: &Config,
    aws_profile: Option<&str>,
) -> Vec<String> {
    let ReferenceInput { noun, field } = secret;
    let item = item_name(&plan.auth);
    let onepassword = &config.onepassword;
    let mut texts = Vec::new();
    let mut examples = Vec::new();
    if is_installed(&onepassword.cli_path) {
        texts.extend(plan.store.clone());
        let vault = onepassword.vault.as_deref().unwrap_or(ANY_VAULT);
        examples.push(format!("op://{vault}/{item}/{field}"));
    }
    if let Some(profile) = aws_profile {
        if examples.is_empty() {
            texts.push(format!(
                "kurama never stores the {noun}; it reads it from AWS. First create a secret in \
                 Secrets Manager, or a SecureString in Parameter Store, that the profile \
                 {profile} can read."
            ));
        }
        let example = |scheme| format!("{scheme}://{profile}/{item}/{field}");
        examples.extend(["aws-secrets", "aws-ssm"].map(example));
    }
    texts.push(if examples.is_empty() {
        format!(
            "kurama never stores the {noun}; it reads it from 1Password or AWS. Install the \
             1Password CLI (https://developer.1password.com/docs/cli), keep the {noun} there, \
             and type its reference: op://{ANY_VAULT}/{item}/{field}. You can save now and \
             install it later."
        )
    } else {
        let examples = examples.join("\n  ");
        format!("References kurama can read here look like:\n  {examples}")
    });
    texts
}

/// The answer `error` is about, with the reason the command line gives, less
/// the options a screen does not have. `None` for a failure of anything else.
fn refused_answer(preset: &'static Preset, error: &anyhow::Error) -> Option<PlannedProvider> {
    let input = |key: &str| preset.input(key).map(Asked::Input);
    let (asked, why) = match error.downcast_ref::<PresetError>() {
        Some(PresetError::LiteralSecret { key }) => {
            let secret = preset.input(key)?.secret.as_ref()?;
            (input(key)?, literal_refusal(secret.noun))
        }
        Some(PresetError::InputRefused { key, why }) => (input(key)?, why.clone()),
        Some(taken @ PresetError::ApiTaken { .. }) => (Asked::ApiName, taken.to_string()),
        Some(taken @ PresetError::AuthIncompatible { .. }) => (Asked::AuthName, taken.to_string()),
        Some(_) => return None,
        None => match error.downcast_ref::<InputError>() {
            Some(InputError::Section(taken @ CoreError::AuthNamedLikeAwsProfile(_))) => {
                (Asked::AuthName, taken.to_string())
            }
            _ => return None,
        },
    };
    Some(PlannedProvider::Refuses { asked, why })
}

#[cfg(test)]
#[path = "provider_writer_tests.rs"]
mod tests;
