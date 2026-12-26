//! `kurama diagnose <ARN>` where config.toml allows no diagnosis: a person at the terminal is shown the `[agent.step_functions]` that would allow this state machine, and it is written once they say yes.
//!
//! The section comes from the ARN and the AWS files alone, without a call to
//! AWS. Only where there is none: one that is there is never widened or
//! replaced here. An agent's run and one without a terminal are asked nothing.

use anyhow::{Context, Result};

use crate::adapters::config::Config;
use crate::adapters::config::writer::ConfigFile;
use crate::adapters::profile::load_profiles;
use crate::console::ask;
use crate::domain::functions::step_functions::{Denied, Policy};
use crate::shell::approval::save_config;
use crate::shell::tui::terminal::can_ask_a_person;
use crate::shell::typed_input::{drop_typed, read_line};

/// The configuration that allows the state machine of the execution `arn`.
pub async fn ask_to_allow(arn: &str, uid: u32) -> Result<Config> {
    if !can_ask_a_person() {
        return Err(Denied::NotConfigured.into());
    }
    let profiles = load_profiles().map_err(|_| Denied::Unchecked)?;
    let mut fitting: Vec<_> = profiles
        .iter()
        .filter_map(|profile| Policy::for_execution(arn, uid, profile))
        .collect();
    fitting.sort_by(|one, other| one.profile.cmp(&other.profile));
    let policy = choose(fitting).await.ok_or(Denied::NotConfigured)?;
    let section = format!("[agent.step_functions]\n{}", toml::to_string(&policy)?);
    let file = ConfigFile::open()?;
    let validated = file.validate(&file.append(&section)?).await;
    let validated = validated.context("[agent.step_functions] cannot be added to config.toml")?;
    let path = file.path().display();
    drop_typed();
    ask(&format!(
        "Nothing may be diagnosed yet. This allows it for the executions of one state machine, \
         to you and to the agents you run.\nThe name of a state is withheld until it is in \
         `states`.\n\n{section}\nAdd it to {path}? [y/N] "
    ));
    let answer = read_line().await.unwrap_or_default();
    if !["y", "yes"].contains(&answer.trim().to_lowercase().as_str()) {
        return Err(Denied::NotConfigured.into());
    }
    save_config(&file, validated)?;
    Config::load().await
}

/// The one a person takes, without a question where there is one alone.
async fn choose(mut fitting: Vec<Policy>) -> Option<Policy> {
    if fitting.is_empty() {
        ask(
            "No AWS profile fits this ARN: one with a role_arn in the ACCOUNT and the REGION of \
             arn:aws:states:REGION:ACCOUNT:execution:NAME:ID.\n",
        );
    }
    if fitting.len() > 1 {
        drop_typed();
        for (index, policy) in fitting.iter().enumerate() {
            ask(&format!(
                "{:>3}  {}  {}\n",
                index + 1,
                policy.profile,
                policy.role_arn
            ));
        }
        ask("Which profile reads the executions? Its number: ");
        let number: usize = read_line().await?.trim().parse().ok()?;
        fitting = fitting.into_iter().skip(number.checked_sub(1)?).collect();
    }
    fitting.into_iter().next()
}
