//! The first step of `kurama preset setup`: the preset's sections in config.toml, with a secret that was not given asked of the person at the terminal, tried and kept (`key_proof`) before anything is written.

use anyhow::Result;
use serde::Serialize;

use super::preset::{CheckedPlan, check_plan, plan_against_file};
use super::preset_setup::{SetupMode, Step, StepState, failed_step, resume_command};
use crate::adapters::config::Config;
use crate::adapters::config::writer::ConfigFile;
use crate::adapters::pasted_keys;
use crate::console::ask;
use crate::domain::functions::operation_command::shell_quote;
use crate::domain::functions::pasted_key::Pasted;
use crate::domain::functions::preset_render::{AuthAction, PresetError, PresetPlan, PresetRequest};
use crate::domain::types::preset::{Input, Preset, ReferenceInput};
use crate::domain::types::{Secret, SecretRef};
use crate::ports::PastedKeyError;
use crate::shell::key_prompt::{KeyQuestion, can_ask_for_a_key};
use crate::shell::key_proof::{Proof, keep_key, proving_host, try_key};

/// The `[auth.*]` the API uses and what `configure` did with it: `add`,
/// `reuse` (a compatible one the file had), or `kept` (the `[api.*]` was
/// already there, with whatever auth it names).
#[derive(Debug, Serialize)]
pub struct AuthOutcome {
    pub name: Option<String>,
    pub action: &'static str,
}

/// What `configure` did, for the report.
#[derive(Default)]
pub struct Configured {
    pub path: Option<String>,
    pub auth: Option<AuthOutcome>,
    pub toml: Option<String>,
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
    /// What the provider said of the key a person pasted.
    pub proof: Option<Proof>,
    /// What the sections still need, and how to come by it.
    needs: Option<(String, Vec<String>)>,
}

/// The `[api.*]` kept when config.toml has it, else the preset's sections
/// appended (planned and checked only on a dry run); the error that stops
/// the run.
pub async fn configure(
    preset: &'static Preset,
    request: &PresetRequest,
    mode: SetupMode,
    configured: &mut Configured,
) -> (Step, Option<anyhow::Error>) {
    match add_sections(preset, request, mode, configured).await {
        Ok(step) => (step, None),
        Err(error) => {
            let (failed, error) = failed_step("configure", error);
            let step = match configured.needs.take() {
                Some((needs, setup)) => {
                    Step::new("configure", StepState::NeedsAction, needs).next(setup)
                }
                None => failed,
            };
            (step, Some(error))
        }
    }
}

async fn add_sections(
    preset: &'static Preset,
    request: &PresetRequest,
    mode: SetupMode,
    configured: &mut Configured,
) -> Result<Step> {
    let file = ConfigFile::open()?;
    let path = file.path().display().to_string();
    configured.path = Some(path.clone());
    let api_name = request.api_name(preset);
    let config = Config::parse(file.content())?;
    if let Some(api) = config.api.get(api_name) {
        configured.auth = Some(AuthOutcome {
            name: api.auth.clone(),
            action: "kept",
        });
        let detail = format!("[api.{api_name}] is already in {path}; kept as it is");
        return Ok(Step::new("configure", StepState::Done, detail));
    }
    let mut planned = plan_sections(preset, request, configured).await?;
    let mut key = None;
    let asks = planned.asks.filter(|_| mode != SetupMode::DryRun);
    if let Some((input, secret)) = asks {
        match ask_for_the_secret(preset, secret, request, &planned, mode).await? {
            Given::Key(pasted, proof) => {
                key = Some(pasted);
                configured.proof = Some(proof);
            }
            Given::Reference(reference) => {
                let mut request = request.clone();
                request.inputs.insert(input.key.into(), reference);
                planned = plan_sections(preset, &request, configured).await?;
            }
        }
    }
    let Planned {
        file,
        plan,
        checked,
        asks,
    } = planned;
    let what = describe_sections(&plan, &checked.units);
    configured.warnings = checked.validated.warnings.clone();
    configured.toml = plan.fragment.ok();
    configured.changes = checked.changes;
    if mode == SetupMode::DryRun {
        let first = asks.map_or_else(String::new, |(_, secret)| {
            format!("ask for the {} and ", secret.noun)
        });
        let detail = format!("would {first}add {what} to {path}; nothing was written");
        return Ok(Step::new("configure", StepState::Planned, detail));
    }
    let mut detail = format!("added {what} to {path}");
    match (key, asks) {
        (Some(key), Some((_, secret))) => {
            keep_key(&plan.auth, &key, &file, checked.validated)?;
            let store = pasted_keys::find_store(&plan.auth)?;
            detail.push_str(&format!("; the {} is in the {store}", secret.noun));
        }
        _ => file.save(checked.validated)?,
    }
    Ok(Step::new("configure", StepState::Done, detail))
}

/// The sections as they pass every check.
struct Planned {
    file: ConfigFile,
    plan: PresetPlan,
    checked: CheckedPlan,
    /// The input of the key they name and a person is still to be asked for.
    asks: Option<(&'static Input, &'static ReferenceInput)>,
}

/// Plan the sections of `request`. A secret that is all they lack is planned
/// as the key a person pastes, where one can be asked and it can be kept.
async fn plan_sections(
    preset: &'static Preset,
    request: &PresetRequest,
    configured: &mut Configured,
) -> Result<Planned> {
    let (mut file, mut plan) = plan_against_file(preset.id, request)?;
    configured.auth = Some(AuthOutcome {
        name: Some(plan.auth.clone()),
        action: plan.auth_action.as_str(),
    });
    let mut asks = None;
    if let Err(PresetError::MissingInputs { id, keys }) = &plan.fragment {
        let secret = preset.secret_input();
        let mut others = keys.clone();
        others.retain(|key| secret.is_none_or(|(input, _)| input.key != key));
        let kept = secret.filter(|_| pasted_keys::find_store(&plan.auth).is_ok());
        let can_ask = can_ask_for_a_key();
        asks = kept.filter(|_| others.is_empty() && can_ask);
        let Some((input, _)) = asks else {
            let error = match kept {
                Some((_, secret)) if others.is_empty() => PastedKeyError::NobodyToAsk {
                    noun: secret.noun.to_owned(),
                    name: plan.auth.clone(),
                    command: asking_command(preset, request),
                }
                .into(),
                Some(_) if can_ask => PresetError::MissingInputs {
                    id: id.clone(),
                    keys: others,
                }
                .into(),
                _ => plan.fragment.clone().expect_err("matched above").into(),
            };
            let needs = format!("preset {id} needs {}", keys.join(", "));
            configured.needs = Some((needs, plan.setup));
            return Err(error);
        };
        let mut request = request.clone();
        let reference = SecretRef::name_pasted_key(&plan.auth);
        request.inputs.insert(input.key.into(), reference);
        (file, plan) = plan_against_file(preset.id, &request)?;
    }
    let checked = check_plan(&file, &plan).await?;
    Ok(Planned {
        file,
        plan,
        checked,
        asks,
    })
}

/// The sections, by name, and what they do with the `[auth.*]`.
fn describe_sections(plan: &PresetPlan, units: &[String]) -> String {
    let sections: Vec<String> = units.iter().map(|unit| format!("[{unit}]")).collect();
    let sections = sections.join(", ");
    match (plan.auth_action, &plan.scopes) {
        (AuthAction::Add, _) => sections,
        (AuthAction::Reuse, None) => format!("{sections} (reuses [auth.{}])", plan.auth),
        (AuthAction::Reuse, Some(scopes)) => format!(
            "{sections} (reuses [auth.{}], with the scope {} added)",
            plan.auth,
            scopes.new.join(", ")
        ),
    }
}

/// The command a person runs in a terminal to be asked for the secret.
fn asking_command(preset: &Preset, request: &PresetRequest) -> String {
    let mut command = resume_command(preset, request);
    for (key, value) in &request.inputs {
        command.push_str(&format!(
            " --set {}",
            shell_quote(&format!("{key}={value}"))
        ));
    }
    command
}

enum Given {
    Key(Secret, Proof),
    Reference(String),
}

/// Ask until the provider takes the key; the person ends it with Enter.
async fn ask_for_the_secret(
    preset: &'static Preset,
    secret: &ReferenceInput,
    request: &PresetRequest,
    planned: &Planned,
    mode: SetupMode,
) -> Result<Given> {
    let Planned { plan, checked, .. } = planned;
    let config = checked.validated.config()?;
    let noun = secret.noun;
    let command = asking_command(preset, request);
    let question = KeyQuestion {
        noun,
        name: &plan.auth,
        command: &command,
    };
    let host = config
        .api_profile(&plan.api)
        .and_then(|api| proving_host(preset, api))
        .filter(|_| mode == SetupMode::Full);
    ask(&format!(
        "{}\n{}It is kept in the {}, and config.toml only names it.\n",
        plan.at_provider.join("\n"),
        host.map_or_else(String::new, |host| format!(
            "kurama tries the {noun} at {host} first. "
        )),
        pasted_keys::find_store(&plan.auth)?
    ));
    loop {
        let key = match question.ask().await? {
            Pasted::Reference(reference) => return Ok(Given::Reference(reference)),
            Pasted::Key(key) => key,
        };
        let proof = match mode {
            SetupMode::Offline => Proof::Untried,
            SetupMode::Full | SetupMode::DryRun => {
                try_key(preset, config.clone(), &plan.api, key.clone()).await?
            }
        };
        match proof {
            Proof::Refused(why) => ask(&format!("{why}\n")),
            proof => return Ok(Given::Key(key, proof)),
        }
    }
}
