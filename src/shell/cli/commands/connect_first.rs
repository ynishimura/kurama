//! A command that names a preset nothing is connected for: at a terminal it is connected first, with the first step of `kurama preset setup`, and the command goes on with the sections that are there then.
//!
//! Everything of it goes to stderr; stdout is the command's. An agent's run and
//! one without a terminal are asked nothing and write nothing: they end with the
//! error of the unknown name, which names the one command a person runs.

use anyhow::Result;

use super::preset_configure::{Configured, configure};
use super::preset_setup::{SetupMode, asking_command};
use crate::adapters::config::Config;
use crate::console::progress;
use crate::domain::functions::preset_render::PresetRequest;
use crate::domain::types::preset::{Preset, find_preset};
use crate::shell::audit::forget_request;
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
/// where a person wrote an `[auth.*]` of that name, which goes to no host they
/// did not say.
pub async fn connect_first(
    name: &str,
    config: Config,
    goes_on: bool,
    unknown: anyhow::Error,
) -> Result<Config> {
    let Some((preset, request)) = find_setup(name, &config) else {
        return Err(unknown);
    };
    if !goes_on || config.auth.contains_key(name) || !can_ask_a_person() {
        return Err(name_setup(name, &config, unknown));
    }
    progress!("# '{name}' is not connected yet; connecting it first");
    let mut configured = Configured::default();
    let (step, error) = configure(preset, &request, SetupMode::Full, &mut configured).await;
    if let Some(error) = error {
        let Some((_, plan)) = configured.needs else {
            return Err(error);
        };
        // The last step is the command, which the hint names.
        for step in &plan.setup[..plan.setup.len() - 1] {
            progress!("{step}");
        }
        return Err(error.context(NotConnected {
            name: name.to_owned(),
            command: plan.command,
        }));
    }
    forget_request();
    progress!("# {}", step.detail);
    for warning in configured.warnings {
        progress!("# warning: {warning}");
    }
    Config::load().await
}

/// `unknown`, with the command that connects `name` where a preset has it.
pub fn name_setup(name: &str, config: &Config, unknown: anyhow::Error) -> anyhow::Error {
    match find_setup(name, config) {
        Some((preset, request)) => unknown.context(NotConnected {
            name: name.to_owned(),
            command: asking_command(preset, &request),
        }),
        None => unknown,
    }
}

/// The preset called `name`, for sections of that name: some presets have a
/// section of another one. `None` where config.toml has the `[api.*]`, which a
/// setup would keep as it is.
fn find_setup(name: &str, config: &Config) -> Option<(&'static Preset, PresetRequest)> {
    let preset = find_preset(name).filter(|_| !config.api.contains_key(name))?;
    let request = PresetRequest {
        api_name: (preset.api.name != name).then(|| name.to_owned()),
        ..PresetRequest::default()
    };
    Some((preset, request))
}
