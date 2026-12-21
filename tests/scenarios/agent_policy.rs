//! Match the IDs generated for two separate reads across command output and audit.

use crate::support::{Scenario, run};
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
