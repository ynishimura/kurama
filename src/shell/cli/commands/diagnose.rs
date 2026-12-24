//! Diagnose one authorized Step Functions execution, print the section that authorizes it, or demonstrate the policy offline.

use std::sync::Arc;
use std::time::Duration;

use crate::adapters::aws::step_functions::read_failure;
use crate::adapters::config::Config;
use crate::adapters::config::references::check_diagnosis;
use crate::adapters::profile::{find_profile, load_profiles};
use crate::domain::functions::error_mapping::StsErrorKind;
use crate::domain::functions::step_functions::{Denied, Policy, ReadFailed, RoleUnavailable};
use crate::domain::types::audit::Decision;
use crate::domain::types::{Profile, Secret};
use crate::ports::AwsProfileCredentials;
use crate::shell::audit;
use crate::shell::aws_profile_credentials::AssumeRoleCredentials;
use crate::shell::cli::executor::CliExecutorError;
use crate::shell::executor::ExecutorError;
use clap::{Arg, ArgAction, ArgGroup, Command, ValueHint};
use serde_json::json;

pub fn command() -> Command {
    Command::new("diagnose")
        .about("Diagnose a failed Standard execution allowed by [agent.step_functions] (JSON)")
        .arg(
            Arg::new("execution")
                .value_name("ARN")
                .value_hint(ValueHint::Other)
                .help("AWS Step Functions execution ARN"),
        )
        .arg(
            Arg::new("sample")
                .long("sample")
                .action(ArgAction::SetTrue)
                .help("Try synthetic successes and refusals offline, without configuration or AWS"),
        )
        .group(
            ArgGroup::new("subject")
                .args(["execution", "sample"])
                .required(true),
        )
        .arg(
            Arg::new("setup")
                .long("setup")
                .value_name("PROFILE")
                .value_hint(ValueHint::Other)
                .conflicts_with("sample")
                .help("Print the [agent.step_functions] section that allows the executions of this state machine to be read with an AWS profile, for `kurama config add`; no AWS call"),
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
    audit::note_diagnosis(&request_id, uid, Decision::Deny);
    let config = Arc::new(config);
    let policy = config
        .agent
        .step_functions
        .as_ref()
        .ok_or(Denied::NotConfigured)?;
    let roles = AssumeRoleCredentials::new(Arc::clone(&config));
    let profile = check_diagnosis(policy, &load_profiles()?)?;
    let approved = policy.authorize(uid, arn.expose(), profile)?;
    audit::note_diagnosis(&request_id, uid, Decision::Allow);
    // A person may be typing an MFA code: only the reads have a deadline.
    let credentials = roles
        .assume_role(approved.profile())
        .await
        .map_err(|error| drop_foreign_text(error, approved.profile().name()))?;
    let reads = read_failure(&approved, &credentials);
    let diagnosis = tokio::time::timeout(Duration::from_secs(30), reads)
        .await
        .map_err(|_| ReadFailed::Unverified)??;
    let mut answer = serde_json::to_value(diagnosis)?;
    answer["request_id"] = request_id.into();
    println!("{answer}");
    Ok(())
}

/// `--setup`: the section for `kurama config add --file -`, on stdout.
pub fn print_setup(arn: &Secret, profile: &str) -> anyhow::Result<()> {
    let profiles = load_profiles()?;
    let profile = find_profile(&profiles, profile)
        .ok_or_else(|| CliExecutorError::ProfileNotFound(profile.to_owned()))?;
    let uid = rustix::process::geteuid().as_raw();
    let policy = Policy::for_execution(uid, arn.expose(), &profile)?;
    print!(
        "# Lets this user diagnose the failed executions of one state machine.\n\
         # An answer names a state only when `states` lists it.\n\
         [agent.step_functions]\n{}",
        toml::to_string(&policy)?
    );
    Ok(())
}

/// A refused or failed session by its kind alone. An MFA code that is missing
/// keeps its own error, whose hint says how to give one.
fn drop_foreign_text(error: anyhow::Error, profile: &str) -> anyhow::Error {
    let kind = error.chain().find_map(|cause| match cause.downcast_ref()? {
        ExecutorError::StsFailed { kind, .. } => Some(kind.clone()),
        ExecutorError::SessionDenied { .. } => Some(StsErrorKind::AccessDenied),
        _ => None,
    });
    let profile = profile.to_owned();
    kind.map_or(error, |kind| RoleUnavailable { kind, profile }.into())
}

/// Exercise the same policy and projection as a live read, with no runtime,
/// user configuration or credential provider in the sample path.
pub fn print_sample() -> anyhow::Result<()> {
    const ARN: &str = "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed";
    let policy = Policy {
        uid: 501,
        profile: "sample".into(),
        role_arn: "arn:aws:iam::123456789012:role/Sample".into(),
        state_machine_arn: "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders".into(),
        states: vec!["Charge".into()],
    };
    let mut profile = Profile::new(&policy.profile).with_region_raw("ap-northeast-1");
    profile.set_role_arn(&policy.role_arn);
    let decision = |uid, arn: &str| {
        if policy.authorize(uid, arn, profile.clone()).is_ok() {
            "allow"
        } else {
            "deny"
        }
    };
    let request = policy.authorize(policy.uid, ARN, profile.clone())?;
    request.check_description(serde_json::from_value(json!({
        "executionArn": ARN,
        "stateMachineArn": policy.state_machine_arn,
        "status": "FAILED"
    }))?)?;
    let mut events = vec![
        json!({"type":"ExecutionFailed", "id":6, "previousEventId":5}),
        json!({"type":"TaskFailed", "id":5, "previousEventId":4}),
        json!({"type":"TaskStarted", "id":4, "previousEventId":3}),
        json!({"type":"TaskScheduled", "id":3, "previousEventId":2}),
        json!({"type":"TaskStateEntered", "id":2, "stateEnteredEventDetails":{"name":"Charge"}}),
    ];
    let linked = request.diagnose(serde_json::from_value(json!({"events": events}))?)?;
    // The same failure, with the state entry beyond the first page.
    events.pop();
    let incomplete = request.diagnose(serde_json::from_value(json!({
        "events": events, "nextToken": "PRIVATE_CURSOR"
    }))?)?;
    let sample = json!({
        "sample": true,
        "linked": linked,
        "wrong_account": decision(policy.uid, &ARN.replace("123456789012", "999999999999")),
        "unapproved_caller": decision(502, ARN),
        "insufficient_evidence": incomplete,
    });
    println!("{}", serde_json::to_string_pretty(&sample)?);
    Ok(())
}
