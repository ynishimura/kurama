//! What the dialog that adds a provider asks of config.toml, with the
//! functions of `kurama preset setup`: the plan of the answers so far, checked
//! with the whole file, and the save of the sections it showed. The plan
//! writes nothing, reads no secret and starts no program.

use anyhow::Result;

use super::add_provider::{Asked, PlannedProvider};
use crate::adapters::auth::op_cli::is_installed;
use crate::adapters::config::Config;
use crate::adapters::config::input::InputError;
use crate::adapters::config::writer::{ConfigFile, Validated};
use crate::adapters::error::CoreError;
use crate::domain::functions::preset_render::{
    ANY_VAULT, LITERAL_SECRET, PresetError, PresetPlan, PresetRequest,
};
use crate::domain::functions::secret_examples::{SecretStores, example_references};
use crate::domain::types::preset::{Input, Preset};
use crate::shell::cli::commands::preset::{PresetInputRejected, check_plan, plan_against_file};
use crate::shell::tui::failure::describe;

/// Sections that passed every check, and the file they passed them with.
pub struct CheckedSections {
    file: ConfigFile,
    validated: Validated,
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
    let onepassword = &config.onepassword;
    let vault = onepassword.vault.as_deref().unwrap_or(ANY_VAULT);
    let stores = SecretStores {
        vault: is_installed(&onepassword.cli_path).then_some(vault),
        aws_profile,
    };
    match plan(preset, request, stores).await {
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
    stores: SecretStores<'_>,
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
        if let Some(field) = input.secret_field {
            texts.extend(secret_help(preset, &plan, field, stores));
        }
        let help = lines_of(&texts);
        return Ok((PlannedProvider::Asks { input, help }, None));
    }
    let (_, validated) = check_plan(&file, &plan).await?;
    texts.extend(validated.warnings.iter().cloned());
    texts.push(format!("Enter adds this to {}:", file.path().display()));
    texts.push(plan.fragment?);
    let preview = PlannedProvider::Previews(lines_of(&texts));
    Ok((preview, Some(CheckedSections { file, validated })))
}

/// The lines of `texts`, a blank one between two of them.
fn lines_of(texts: &[String]) -> Vec<String> {
    texts.join("\n\n").lines().map(str::to_owned).collect()
}

/// How to keep a secret where kurama reads it on this machine.
fn secret_help(
    preset: &Preset,
    plan: &PresetPlan,
    field: &str,
    stores: SecretStores,
) -> Vec<String> {
    let examples = example_references(&preset.auth.item(), field, stores);
    if examples.is_empty() {
        return vec![
            "kurama reads the secret from where it is kept, and nothing is set up here for that \
             yet: an op:// reference needs the 1Password CLI (op), an aws-secrets:// or \
             aws-ssm:// one an AWS profile."
                .to_owned(),
        ];
    }
    let store = plan.store.clone().filter(|_| stores.vault.is_some());
    let accepted = format!(
        "References kurama can read here look like:\n  {}",
        examples.join("\n  ")
    );
    store.into_iter().chain([accepted]).collect()
}

/// The answer `error` is about, with the reason the command line gives, less
/// the options a screen does not have. `None` for a failure of anything else.
fn refused_answer(preset: &'static Preset, error: &anyhow::Error) -> Option<PlannedProvider> {
    let input = |keys: &[String]| -> Option<&'static Input> { preset.input(keys.first()?) };
    let (asked, why) = if let Some(refused) = error.downcast_ref::<PresetError>() {
        match refused {
            PresetError::LiteralSecret { keys } => {
                let input = input(keys)?;
                (
                    Asked::Input(input),
                    format!("{} {LITERAL_SECRET}", input.key),
                )
            }
            PresetError::ApiTaken { .. } => (Asked::ApiName, refused.to_string()),
            PresetError::AuthIncompatible { .. } => (Asked::AuthName, refused.to_string()),
            _ => return None,
        }
    } else if let Some(rejected) = error.downcast_ref::<PresetInputRejected>() {
        (
            Asked::Input(input(&rejected.keys)?),
            rejected.source.to_string(),
        )
    } else if let Some(InputError::Section(taken @ CoreError::AuthNamedLikeAwsProfile(_))) =
        error.downcast_ref::<InputError>()
    {
        (Asked::AuthName, taken.to_string())
    } else {
        return None;
    };
    Some(PlannedProvider::Refuses { asked, why })
}

#[cfg(test)]
#[path = "provider_writer_tests.rs"]
mod tests;
