//! A command that names a preset nothing is connected for: at a terminal it is connected first, with the first step of `kurama preset setup`, and the command goes on with the sections that are there then.
//!
//! Everything of it goes to stderr; stdout is the command's. An agent's run and
//! one without a terminal are asked nothing and write nothing: they end with the
//! error of the unknown name, which names the one command a person runs.

use anyhow::Result;

use super::preset::plan_against_file;
use super::preset_configure::{Configured, configure, plan_sections};
use super::preset_setup::SetupMode;
use crate::adapters::config::Config;
use crate::console::progress;
use crate::domain::functions::preset_render::{AuthAction, PresetError, PresetPlan, PresetRequest};
use crate::domain::types::preset::{Preset, find_preset};
use crate::shell::audit::forget_request;
use crate::shell::key_proof::Proof;
use crate::shell::tui::terminal::can_ask_a_person;

/// The name is a preset's, and this is the command that connects it.
#[derive(Debug, thiserror::Error)]
#[error("'{name}' is not connected yet")]
pub struct NotConnected {
    name: String,
    command: String,
}

impl NotConnected {
    pub fn hint(&self) -> String {
        format!("run `{}` in a terminal", self.command)
    }
}

/// The configuration with `name` connected. `unknown` is the error of the
/// command that does not find it, and stays the error where nobody is asked:
/// also where the command does not go on with the credential (`goes_on`), and
/// where the sections would use an `[auth.*]` that is there. That one is a
/// person's: it is not changed, and its secret goes to no host they did not
/// say. `check` refuses, before the question, what the command would refuse of
/// the sections after it.
pub async fn connect_first(
    name: &str,
    goes_on: bool,
    check: impl FnOnce(&Config) -> Result<()>,
    unknown: anyhow::Error,
) -> Result<Config> {
    let Some((preset, request, plan)) = find_setup(name) else {
        return Err(unknown);
    };
    let not_connected = NotConnected {
        name: name.to_owned(),
        command: plan.command,
    };
    if !goes_on || plan.auth_action == AuthAction::Reuse || !can_ask_a_person() {
        return Err(unknown.context(not_connected));
    }
    let planned = match plan_sections(preset, &request, &mut Configured::default()).await {
        Ok(planned) => planned,
        Err(error) if error.is::<PresetError>() => {
            // The last step is the command, which the hint names.
            let steps = &plan.setup[..plan.setup.len() - 1];
            for line in steps.iter().flat_map(|step| step.lines()) {
                progress!("{line}");
            }
            return Err(error.context(not_connected));
        }
        Err(error) => return Err(error),
    };
    check(&planned.checked.validated.config()?)?;
    progress!("# '{name}' is not connected yet; connecting it first");
    let mut configured = Configured::default();
    let (step, error) = configure(preset, &request, SetupMode::Full, &mut configured).await;
    if let Some(error) = error {
        return Err(error);
    }
    forget_request();
    progress!("# {}", step.detail);
    if let Some(Proof::Limited(why)) = configured.proof {
        progress!("# {why}");
    }
    for warning in configured.warnings {
        progress!("# warning: {warning}");
    }
    Config::load().await
}

/// `unknown`, with the command that connects `name` where a preset has it.
pub fn name_setup(name: &str, unknown: anyhow::Error) -> anyhow::Error {
    match find_setup(name) {
        Some((_, _, plan)) => unknown.context(NotConnected {
            name: name.to_owned(),
            command: plan.command,
        }),
        None => unknown,
    }
}

/// The preset called `name` and its plan for sections of that name: some
/// presets have a section of another one. `None` where config.toml has a
/// section it cannot go beside.
fn find_setup(name: &str) -> Option<(&'static Preset, PresetRequest, PresetPlan)> {
    let preset = find_preset(name)?;
    let request = PresetRequest {
        api_name: (preset.api.name != name).then(|| name.to_owned()),
        ..PresetRequest::default()
    };
    let (_, plan) = plan_against_file(name, &request).ok()?;
    Some((preset, request, plan))
}
