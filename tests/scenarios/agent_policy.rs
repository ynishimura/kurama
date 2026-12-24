//! Match the IDs generated for two separate reads across command output and audit.

use crate::support::{Sandbox, Scenario, run};
use serde_json::Value;

#[test]
fn agent_policy_traces_diagnoses_to_their_audit_decisions() {
    let mut v = run(Scenario::new(
        "agent_policy_traces_diagnoses_to_their_audit_decisions",
        "agent-policy",
        &[
            "diagnose",
            "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed",
            "--json",
        ],
    )
    .with_extra_config(
        r#"
[agent.step_functions]
uid = {uid}
profile = "dev"
role_arn = "arn:aws:iam::123456789012:role/Dev"
state_machine_arn = "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders"
states = ["Charge"]
"#,
    )
    .then_run(&[
        "diagnose",
        "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:truncated",
        "--json",
    ])
    .then_run(&["audit", "--json"]));

    v.expect_exit_code(0)
        .expect_sts_actions(&[])
        .expect_api_calls(0, None);
    let output =
        |index: usize| serde_json::from_str::<Value>(&v.observed.runs[index].stdout).unwrap();
    let answers = [output(0), output(1)];
    let audit = output(2);
    let entries = &audit["entries"];
    v.check(
        "two reads have distinct request IDs and exactly two records",
        entries.as_array().is_some_and(|rows| rows.len() == 2)
            && answers[0]["request_id"] != answers[1]["request_id"],
        "missing or duplicate request IDs",
    );
    for (i, evidence) in ["linked", "incomplete"].iter().enumerate() {
        v.expect_run_sts_actions(i, &["AssumeRole"])
            .expect_run_sigv4_api_calls(i, 2, "states", "ap-northeast-1");
        let answer = &answers[i];
        let entry = &entries[i];
        v.check(
            "the allowed read has the same request ID in the result and the audit log",
            answer["evidence"] == *evidence
                && answer["request_id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("sfn-"))
                && entry["request_id"] == answer["request_id"]
                && entry["command"] == "diagnose"
                && entry["decision"] == "allow"
                && entry["caller_uid"] == rustix::process::geteuid().as_raw()
                && entry["exit_code"] == 0,
            format!("could not match diagnosis {}", i + 1),
        );
    }
    v.finish();
}

/// From nothing to a first answer: the refusal names the command that prints
/// the section, `config add` takes what it prints, also into a file with an
/// `[agent]` table, and the same ARN is then read.
#[test]
fn agent_policy_reaches_a_first_diagnosis_from_an_arn_and_a_profile() {
    const ARN: &str = "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed";
    const EXISTING: &str = "[agent]\nexec_readonly = true\n";
    let scenario = Scenario::new(
        "agent_policy_reaches_a_first_diagnosis_from_an_arn_and_a_profile",
        "agent-policy",
        &[],
    )
    .with_config(EXISTING);
    let mut sandbox = Sandbox::create(&scenario);
    let config = sandbox.kurama_config().to_path_buf();
    let section = config.with_file_name("section.toml");
    let mut runs = vec![
        sandbox.run_cli(&["diagnose", ARN]),
        sandbox.run_cli(&["diagnose", ARN, "--setup", "dev"]),
    ];
    let unchanged = std::fs::read_to_string(&config).unwrap() == EXISTING;
    std::fs::write(&section, &runs[1].stdout).unwrap();
    let add = ["config", "add", "--file", section.to_str().unwrap()];
    runs.push(sandbox.run_cli(&add));
    runs.push(sandbox.run_cli(&add));
    runs.push(sandbox.run_cli(&["config", "check"]));
    runs.push(sandbox.run_cli(&["diagnose", ARN]));
    std::fs::remove_file(&section).unwrap();
    let saved = std::fs::read_to_string(&config).unwrap();

    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    v.keyed_run(0, "refused", |v| {
        v.expect_error("AGENT_POLICY_DENIED", 3)
            .expect_stderr_contains("--setup <PROFILE>")
            .expect_sts_actions(&[])
    });
    v.keyed_run(1, "setup", |v| {
        v.expect_exit_code(0)
            .expect_stderr_empty()
            .expect_stdout_contains("states = []")
            .expect_sts_actions(&[])
            .expect_op_calls(0)
    });
    v.check(
        "printing the section writes nothing",
        unchanged,
        "config.toml changed",
    );
    v.keyed_run(2, "added", |v| {
        v.expect_exit_code(0)
            .expect_stderr_contains("# added [agent.step_functions] to ")
    });
    v.keyed_run(3, "added twice", |v| {
        v.expect_error("CONFIG_INVALID", 2)
            .expect_stderr_contains("[agent.step_functions] is already in ")
    });
    v.check(
        "the existing table keeps its own keys",
        saved.starts_with(EXISTING),
        format!("observed {saved:?}"),
    );
    v.keyed_run(4, "checked", |v| v.expect_exit_code(0));
    v.keyed_run(5, "diagnosed", |v| {
        v.expect_exit_code(0)
            .expect_stdout_contains("\"evidence\":\"withheld\"")
            .expect_sts_actions(&["AssumeRole"])
    });
    v.finish();
}
