//! `kurama diagnose ARN`: one locally authorized Step Functions read, with a fixed JSON result.

use std::sync::Arc;
use std::time::Duration;

use crate::adapters::aws::step_functions::read_failure;
use crate::adapters::config::Config;
use crate::domain::functions::step_functions::{Denied, ReadFailed};
use crate::domain::types::Secret;
use crate::ports::AwsProfileCredentials;
use crate::shell::audit;
use crate::shell::aws_profile_credentials::AssumeRoleCredentials;
use clap::{Arg, ArgAction, Command, ValueHint};

pub fn command() -> Command {
    Command::new("diagnose")
        .about("Diagnose a failed Standard execution allowed by [agent.step_functions] (JSON)")
        .arg(
            Arg::new("execution")
                .required(true)
                .value_name("ARN")
                .value_hint(ValueHint::Other)
                .help("AWS Step Functions execution ARN"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .action(ArgAction::SetTrue)
                .help("Use the JSON error contract as well as the JSON result"),
        )
}

pub async fn run(arn: Secret, config: Config) -> anyhow::Result<()> {
    let uid = rustix::process::geteuid().as_raw();
    let request_id = format!(
        "sfn-{}-{}",
        std::process::id(),
        crate::adapters::clock::now().unix_micros()
    );
    audit::note_diagnosis(&request_id, uid, "deny");
    let config = Arc::new(config);
    let policy = config.agent.step_functions.as_ref().ok_or(Denied)?;
    let roles = AssumeRoleCredentials::new(Arc::clone(&config));
    let profile = roles
        .load_profile(&policy.profile)
        .await
        .map_err(|_| Denied)?;
    let approved = policy.authorize(uid, arn.expose(), profile)?;
    audit::note_diagnosis(&request_id, uid, "allow");
    let diagnosis = tokio::time::timeout(Duration::from_secs(30), read_failure(&approved, &roles))
        .await
        .map_err(|_| ReadFailed)??;
    let mut answer = serde_json::to_value(diagnosis)?;
    answer["request_id"] = request_id.into();
    println!("{answer}");
    Ok(())
}
