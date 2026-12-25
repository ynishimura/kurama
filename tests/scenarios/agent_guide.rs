//! The runtime verification scenario of the `agent-guide` feature that
//! compares two whole outputs. The rest are cases under
//! `tests/cases/agent-guide/`.
//! `tests/scenarios/main.rs` holds the naming rule and what each scenario
//! writes.

use crate::support::{Scenario, run};

#[test]
fn agent_json_is_byte_identical_across_runs() {
    let mut v = run(Scenario::new(
        "agent_json_is_byte_identical_across_runs",
        "agent-guide",
        &["agent", "--json"],
    )
    .then_run(&["agent", "--json"]));
    v.expect_exit_code(0)
        .expect_stderr_empty()
        .expect_sts_actions(&[])
        .expect_op_calls(0)
        .expect_no_files_written();
    let runs = v.observed.runs.clone();
    v.check(
        "two runs print the same catalog, byte for byte",
        runs[0].exit_code == Some(0)
            && runs[0].stdout.starts_with("{\"schema_version\":")
            && runs[0].stdout == runs[1].stdout,
        format!(
            "run 0 {} bytes, run 1 {} bytes",
            runs[0].stdout.len(),
            runs[1].stdout.len()
        ),
    );
    v.finish();
}
