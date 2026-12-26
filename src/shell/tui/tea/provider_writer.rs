//! What the dialog that connects a provider asks of config.toml, with the
//! functions of `kurama preset setup`: the plan of the answers so far, checked
//! with the whole file, the trial of a pasted key with it, and the save of the
//! sections it showed. The plan writes nothing, reads no secret and starts no
//! program.

use anyhow::Result;

use super::add_provider::{Asked, PlannedProvider};
use crate::adapters::config::Config;
use crate::adapters::config::input::InputError;
use crate::adapters::config::writer::{ConfigFile, Validated};
use crate::adapters::error::CoreError;
use crate::adapters::program_path::find_program;
use crate::domain::functions::preset_render::{
    ANY_VAULT, AuthAction, PresetError, PresetPlan, PresetRequest, item_name,
};
use crate::domain::types::preset::{Preset, ReferenceInput};
use crate::domain::types::{Secret, SecretRef};
use crate::ports::PastedKeyError;
use crate::shell::approval::save_config;
use crate::shell::cli::commands::preset::{check_plan, plan_against_file};
use crate::shell::cli::commands::preset_setup::asking_command;
use crate::shell::key_proof::{Trial, keep_key, say_replaced};
use crate::shell::tui::failure::describe;

/// The first step where the secret is in 1Password and `op` is not there.
const INSTALL_OP: &str = "install the 1Password CLI:\nhttps://developer.1password.com/docs/cli";

/// What a plan depends on beside the answers.
pub struct Machine<'a> {
    pub config: &'a Config,
    /// The profile an example of a reference names.
    pub aws_profile: Option<&'a str>,
    /// The store that would keep a pasted key.
    pub keeps_keys_in: Option<&'static str>,
    /// Whether it keeps one for this name, which a store that fails does not
    /// say. Nobody is asked.
    pub has_key: fn(&str) -> Result<bool, PastedKeyError>,
}

/// Sections that passed every check, and the file they passed them with.
pub struct CheckedSections {
    auth: String,
    file: ConfigFile,
    validated: Validated,
    /// What tries a pasted key before the save.
    pub trial: Option<Trial>,
    /// What the person has to do before the sections work.
    pub first_step: Option<&'static str>,
}

impl CheckedSections {
    /// Write them, unless the file changed since they were shown, and keep
    /// `key`; the configuration with them.
    pub async fn save(self, key: Option<Secret>) -> Result<Config> {
        match key {
            Some(key) => keep_key(&self.auth, &key, &self.file, self.validated)?,
            None => save_config(&self.file, self.validated)?,
        }
        Config::load().await
    }
}

/// What `request` leads to, and the sections of a preview to save.
pub async fn plan_provider(
    preset: &'static Preset,
    request: &PresetRequest,
    machine: &Machine<'_>,
) -> (PlannedProvider, Option<CheckedSections>) {
    match plan(preset, request, machine).await {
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
    machine: &Machine<'_>,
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
        let mut kept_in = None;
        if let Some(secret) = &input.secret {
            texts.extend(secret_help(&plan, secret, machine));
            kept_in = machine.keeps_keys_in;
            if kept_in.is_some() {
                (machine.has_key)(&plan.auth)?;
            }
        }
        let asks = PlannedProvider::Asks {
            input,
            help: lines_of(&texts),
            kept_in,
        };
        return Ok((asks, None));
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
    let path = file.path().display();
    let given = preset
        .secret_input()
        .and_then(|(input, secret)| Some((request.inputs.get(input.key)?, secret.noun)));
    let mut trial = None;
    let writes = match (given, machine.keeps_keys_in) {
        (Some((reference, noun)), Some(store))
            if *reference == SecretRef::name_pasted_key(&plan.auth) =>
        {
            let command = asking_command(preset, request);
            trial = Trial::plan(preset, validated.config()?, &plan.api, command);
            if (machine.has_key)(&plan.auth)? {
                texts.push(say_replaced(noun, &plan.auth));
            }
            match &trial {
                Some(trial) => format!(
                    "Ctrl-S tries the {noun} at {}, keeps it in the {store} and writes this to \
                     {path}:",
                    trial.host()
                ),
                None => {
                    format!("Ctrl-S keeps the {noun} in the {store} and writes this to {path}:")
                }
            }
        }
        _ => format!("Ctrl-S writes this to {path}:"),
    };
    texts.push(writes);
    if !checked.changes.is_empty() {
        texts.push(checked.changes.join("\n"));
    }
    let fragment = plan.fragment?;
    let has_op = find_program(&machine.config.onepassword.cli_path).is_ok();
    let needs_op = fragment.contains("\"op://") && !has_op;
    texts.push(fragment);
    let previews = PlannedProvider::Previews {
        lines: lines_of(&texts),
        tries_at: trial.as_ref().map(|trial| trial.host().to_owned()),
    };
    let sections = CheckedSections {
        auth: plan.auth,
        file,
        validated,
        trial,
        first_step: needs_op.then_some(INSTALL_OP),
    };
    Ok((previews, Some(sections)))
}

/// The lines of `texts`, a blank one between two of them.
fn lines_of(texts: &[String]) -> Vec<String> {
    texts.join("\n\n").lines().map(str::to_owned).collect()
}

/// Where else than `keeps_keys_in` kurama reads `secret` on this machine.
/// How to put it there is only said where a key cannot be pasted.
fn secret_help(plan: &PresetPlan, secret: &ReferenceInput, machine: &Machine<'_>) -> Vec<String> {
    let ReferenceInput { noun, field } = secret;
    let item = item_name(&plan.auth);
    let onepassword = &machine.config.onepassword;
    let can_paste = machine.keeps_keys_in.is_some();
    let mut texts = Vec::new();
    let mut examples = Vec::new();
    if find_program(&onepassword.cli_path).is_ok() {
        texts.extend(plan.store.clone().filter(|_| !can_paste));
        let vault = onepassword.vault.as_deref().unwrap_or(ANY_VAULT);
        examples.push(format!("op://{vault}/{item}/{field}"));
    }
    if let Some(profile) = machine.aws_profile {
        if examples.is_empty() && !can_paste {
            texts.push(format!(
                "This machine has no store to keep the {noun} in, so kurama reads it from AWS. \
                 First create a secret in Secrets Manager, or a SecureString in Parameter \
                 Store, that the profile {profile} can read."
            ));
        }
        let example = |scheme| format!("{scheme}://{profile}/{item}/{field}");
        examples.extend(["aws-secrets", "aws-ssm"].map(example));
    }
    let shown = examples.join("\n  ");
    match (examples.is_empty(), can_paste) {
        (true, true) => {}
        (false, true) => texts.push(format!(
            "Or type the reference of one that is kept already, such as:\n  {shown}"
        )),
        (true, false) => texts.push(format!(
            "This machine has no store to keep the {noun} in, so kurama reads it from 1Password \
             or AWS. Install the 1Password CLI (https://developer.1password.com/docs/cli), keep \
             the {noun} there, and type its reference: op://{ANY_VAULT}/{item}/{field}. You can \
             save now and install it later."
        )),
        (false, false) => texts.push(format!(
            "References kurama can read here look like:\n  {shown}"
        )),
    }
    texts
}

/// The answer `error` is about, with the reason the command line gives, less
/// the options a screen does not have. `None` for a failure of anything else.
fn refused_answer(preset: &'static Preset, error: &anyhow::Error) -> Option<PlannedProvider> {
    let input = |key: &str| preset.input(key).map(Asked::Input);
    let (asked, why) = match error.downcast_ref::<PresetError>() {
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
