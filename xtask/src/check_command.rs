//! `cargo xtask check`: the integration-side gate -- the static checks,
//! every test (the architecture rules among them) and the scenario coverage
//! -- written to target/agent/verification-report.{json,md}.

use crate::features::load_features;
use crate::gate::Gate;
use crate::verify::{clear_scenario_reports, coverage_gate, mapped_scenarios, write_report};
use crate::{DuckDb, branch_check, root, static_checks, sweep};

/// What ships: DuckDB compiled from source into every binary.
pub(crate) const DUCKDB: DuckDb = DuckDb::Bundled;

pub(crate) fn check() -> Result<(), String> {
    branch_check::refuse_a_foreign_target_dir()?;
    // One heavy gate at a time, across every worktree of this clone.
    let _queue = branch_check::wait_for_gate_lock()?;
    clear_scenario_reports()?;
    let mut gates = Vec::new();
    let mut failed = false;

    gates.extend(static_checks::results());
    let args = [
        &["test", "--locked", "--workspace"][..],
        DUCKDB.test_features(),
        &["--no-fail-fast"],
    ]
    .concat();
    eprintln!("==> tests: cargo {}", args.join(" "));
    let output = DUCKDB
        .cargo()?
        .args(&args)
        .current_dir(root())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    print!("{stdout}");
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    failed |= !output.status.success();
    gates.push(Gate {
        name: "tests".into(),
        ok: output.status.success(),
        detail: summarize_test_results(&stdout),
    });

    // The tests ran unfiltered, so every scenario the feature map claims should
    // have written a report. One that did not stopped verifying anything.
    if !failed {
        let coverage = coverage_gate(&mapped_scenarios(&load_features()?))?;
        failed |= !coverage.ok;
        gates.push(coverage);
    }

    let sweep = sweep::after_check();
    gates.push(Gate {
        name: "sweep".into(),
        ok: true,
        detail: sweep,
    });

    let report = write_report("all", gates)?;
    println!("{report}");
    if failed {
        Err("check failed".into())
    } else {
        eprintln!("==> all checks passed");
        Ok(())
    }
}

/// "N passed, M failed" from every `test result:` line in cargo test output.
fn summarize_test_results(output: &str) -> String {
    let mut passed = 0;
    let mut failed = 0;
    for line in output.lines().filter(|l| l.starts_with("test result:")) {
        for part in line.split(';') {
            let words: Vec<&str> = part.split_whitespace().collect();
            let number = words
                .iter()
                .find_map(|w| w.parse::<usize>().ok())
                .unwrap_or(0);
            if part.contains("passed") {
                passed += number;
            } else if part.contains("failed") {
                failed += number;
            }
        }
    }
    format!("{passed} passed, {failed} failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_summary_sums_every_target() {
        let output = "test result: ok. 3 passed; 0 failed; 1 ignored\n\
                      test result: FAILED. 2 passed; 1 failed; 0 ignored\n";
        assert_eq!(summarize_test_results(output), "5 passed, 1 failed");
    }
}
