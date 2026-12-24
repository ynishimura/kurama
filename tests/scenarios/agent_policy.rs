//! Match the IDs generated for two separate reads across command output and audit.

use crate::support::tui::{self, Key};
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

/// From nothing to a first answer: `config add` takes the section and an
/// `[mcp]` without a token into a file with an `[agent]` table, and the ARN
/// refused before is then read. A key that does not fit is named and corrected
/// with the commands of the hints.
#[test]
fn agent_policy_a_saved_section_allows_a_first_diagnosis() {
    const ARN: &str = "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed";
    const EXISTING: &str = "[agent]\nexec_readonly = true\n";
    let scenario = Scenario::new(
        "agent_policy_a_saved_section_allows_a_first_diagnosis",
        "agent-policy",
        &[],
    )
    .with_config(EXISTING);
    let mut sandbox = Sandbox::create(&scenario);
    let config = sandbox.kurama_config().to_path_buf();
    let input = config.with_file_name("section.toml");
    let uid = rustix::process::geteuid().as_raw();
    let section = |uid: u32| {
        format!(
            r#"[agent.step_functions]
uid = {uid}
profile = "dev"
role_arn = "arn:aws:iam::123456789012:role/Dev"
state_machine_arn = "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders"

[mcp]
tools = ["diagnose_execution"]
"#
        )
    };
    let add = ["config", "add", "--file", input.to_str().unwrap()];
    let mut runs = vec![sandbox.run_cli(&["diagnose", ARN])];
    std::fs::write(&input, section(uid + 1)).unwrap();
    runs.push(sandbox.run_cli(&add));
    runs.push(sandbox.run_cli(&add));
    runs.push(sandbox.run_cli(&["config", "check"]));
    let own = uid.to_string();
    runs.push(sandbox.run_cli(&["config", "set", "agent.step_functions.uid", &own]));
    runs.push(sandbox.run_cli(&["diagnose", ARN]));
    std::fs::remove_file(&input).unwrap();
    let saved = std::fs::read_to_string(&config).unwrap();

    let mut v = sandbox.finish(scenario.id, scenario.feature, runs, vec![]);
    v.keyed_run(0, "refused", |v| {
        v.expect_error("AGENT_POLICY_DENIED", 3)
            .expect_stderr_contains("config.toml has no [agent.step_functions]")
            .expect_sts_actions(&[])
    });
    v.keyed_run(1, "added", |v| {
        v.expect_exit_code(0)
            .expect_stderr_contains("# added [agent.step_functions], [mcp] to ")
    });
    v.keyed_run(2, "added twice", |v| {
        v.expect_error("CONFIG_INVALID", 2)
            .expect_stderr_contains("`kurama config set agent.step_functions.KEY VALUE` changes")
    });
    v.keyed_run(3, "of another user", |v| {
        v.expect_exit_code(2)
            .expect_stdout_contains("[agent.step_functions] uid is ")
    });
    v.check(
        "the existing table keeps its own keys",
        saved == format!("{EXISTING}\n{}", section(uid)),
        format!("observed {saved:?}"),
    );
    v.keyed_run(4, "corrected", |v| v.expect_exit_code(0));
    v.keyed_run(5, "diagnosed", |v| {
        v.expect_exit_code(0)
            .expect_stdout_contains("\"evidence\":\"withheld\"")
            .expect_sts_actions(&["AssumeRole"])
    });
    v.finish();
}

/// Wide enough for the hint, and tall enough for the section and its question.
const TALL: tui::Size = tui::Size {
    cols: 240,
    rows: 40,
};
const ORDERS: &str = "arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed";
const WHICH: &str = "Which profile reads the executions? Its number:";

/// Two profiles have a role in the account. The person takes one, reads what
/// would be added and agrees; the state machine may be read from then on, and
/// no other.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn agent_policy_a_person_allows_a_state_machine_where_it_is_first_diagnosed() {
    let mut t = tui::launch_command(
        Scenario::tui("agent_policy_a_person_allows_a_state_machine_where_it_is_first_diagnosed")
            .for_feature("agent-policy")
            .with_config("[agent]\nexec_readonly = true\n"),
        TALL,
        &["diagnose", ORDERS, "--json"],
    );
    t.wait_for(WHICH)
        .expect_text("1  dev  arn:aws:iam::123456789012:role/Dev")
        .expect_text("2  ops-mfa  arn:aws:iam::123456789012:role/Ops")
        .type_text("1")
        .key(Key::Enter)
        .wait_for("config.toml? [y/N]")
        .expect_text("role_arn = \"arn:aws:iam::123456789012:role/Dev\"")
        .expect_text("stateMachine:Orders\"")
        .expect_text("states = []")
        .type_text("y")
        .key(Key::Enter)
        .wait_for("\"evidence\":\"withheld\"");
    let other = ORDERS.replace("Orders", "Refunds");
    let mut v = t.exit_then_run(&[&["diagnose", ORDERS, "--json"], &["diagnose", &other]]);
    v.expect_run_sts_actions(0, &["AssumeRole"]);
    v.keyed_run(1, "allowed from then on", |v| {
        v.expect_exit_code(0)
            .expect_stdout_contains("\"evidence\":\"withheld\"")
    });
    v.keyed_run(2, "of another state machine", |v| {
        v.expect_error("AGENT_POLICY_DENIED", 3)
            .expect_sts_actions(&[])
    });
    v.finish();
}

/// Neither Enter nor a number that is not listed adds anything, and neither
/// calls AWS. A yes that was typed before its question is none.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn agent_policy_nothing_is_allowed_without_a_yes() {
    for answers in [&["1\r", "\r"][..], &["1\ry\r", "\r"], &["3\r"], &["\r"]] {
        let mut t = tui::launch_command(
            Scenario::tui("agent_policy_nothing_is_allowed_without_a_yes")
                .for_feature("agent-policy"),
            TALL,
            &["diagnose", ORDERS],
        );
        for (question, answer) in [WHICH, "config.toml? [y/N]"].iter().zip(answers) {
            t.wait_for(question).type_text(answer);
        }
        t.wait_for("error[AGENT_POLICY_DENIED]: no execution may be diagnosed");
        let mut v = t.exit();
        v.expect_exit_code(3)
            .expect_sts_actions(&[])
            .expect_api_calls(0, None)
            .expect_files_written(&["home/.local/state/kurama/audit.jsonl"]);
        v.finish();
    }
}

/// An inline table takes no section after it: the error says what could not
/// be added, before anything is asked about it.
#[test]
#[cfg_attr(not(feature = "test-fakes"), ignore = "needs --features test-fakes")]
fn agent_policy_a_section_that_cannot_be_added_is_named() {
    const INLINE: &str = "agent = { exec_readonly = true }\n";
    let mut t = tui::launch_command(
        Scenario::tui("agent_policy_a_section_that_cannot_be_added_is_named")
            .for_feature("agent-policy")
            .with_config(INLINE),
        TALL,
        &["diagnose", ORDERS],
    );
    t.wait_for(WHICH)
        .type_text("1\r")
        .wait_for("error[CONFIG_INVALID]: [agent.step_functions] cannot be added to config.toml: ");
    let mut v = t.exit();
    v.expect_exit_code(2).expect_sts_actions(&[]);
    v.finish();
}
