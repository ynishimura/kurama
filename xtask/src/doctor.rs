//! `cargo xtask doctor`: whether the toolchain, the feature map, its test
//! filters and scenario names, and the fakes are ready.

use std::process::Command;

use crate::features::{FeatureMap, load_features};
use crate::impact::{claimed_files, default_base, derived_filter, test_filters};
use crate::verify::{list_scenarios, mapped_scenarios, qualify_scenarios, test_names};
use crate::{TEST_FEATURES, cargo, cargo_has, git, plugin_installed, root, run_in_root};

pub(crate) fn doctor() -> Result<(), String> {
    let mut failed = false;
    let mut report = |ok: bool, name: &str, detail: String| {
        println!("{} {name}: {detail}", if ok { "ok  " } else { "FAIL" });
        failed |= !ok;
    };

    let required = read_rust_version()?;
    let rustc = run_in_root("rustc", &["--version"]).unwrap_or_default();
    let installed = rustc.split_whitespace().nth(1).unwrap_or("").to_string();
    report(
        version_at_least(&installed, &required),
        "rust toolchain",
        format!("{installed} (requires {required})"),
    );
    for (tool, subcommand) in [("cargo-fmt", "fmt"), ("cargo-clippy", "clippy")] {
        let ok = cargo_has(subcommand);
        report(
            ok,
            tool,
            if ok {
                "installed".into()
            } else {
                "missing (rustup component add)".into()
            },
        );
    }
    let git_ok = git(&["rev-parse", "--is-inside-work-tree"]).is_ok();
    report(
        git_ok,
        "git",
        format!(
            "base for impact: {} (branch-check, mutate and scenarios-check use it too)",
            default_base()
        ),
    );

    feature_map_checks(&mut report);
    for fake in ["op", "open"] {
        let path = root().join("tests/fakes").join(fake);
        let ok = Command::new(&path)
            .arg("--version")
            .env("KURAMA_FAKE_OP_LOG", "")
            .env("KURAMA_FAKE_OPEN_LOG", "")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        report(
            ok,
            &format!("fake {fake}"),
            format!("{} executable", path.display()),
        );
    }
    let zsh = Command::new("zsh")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    optional(
        "zsh",
        zsh,
        "available",
        "missing; shell integration test is skipped",
    );
    optional(
        "cargo-machete",
        plugin_installed("cargo-machete"),
        "installed; `cargo xtask check` runs it",
        "optional: cargo install --locked cargo-machete (unused dependency gate)",
    );
    optional(
        "cargo-sweep",
        plugin_installed("cargo-sweep"),
        "installed; `cargo xtask check` caps target/ at 12GB",
        "optional: mise run setup or cargo install --locked cargo-sweep",
    );
    optional(
        "cargo-llvm-cov",
        cargo_has("llvm-cov"),
        "installed",
        "optional, for coverage",
    );
    readme_translation();

    if failed {
        Err("doctor found problems".into())
    } else {
        Ok(())
    }
}

/// The `.agent/features/` checks: every path exists, every test filter
/// selects a test, no declared filter is one a path implies, and every
/// scenario name resolves to a test.
fn feature_map_checks(report: &mut impl FnMut(bool, &str, String)) {
    match load_features() {
        Ok(features) => {
            let missing: Vec<String> = features
                .values()
                .flat_map(|f| f.files.iter().chain(std::iter::once(&f.entry)))
                .filter(|p| !root().join(p.trim_end_matches('/')).exists())
                .cloned()
                .collect();
            report(
                missing.is_empty(),
                ".agent/features/ paths",
                if missing.is_empty() {
                    format!("{} features", features.len())
                } else {
                    format!("missing {missing:?}")
                },
            );
            match list_all_tests() {
                Ok(tests) => {
                    let empty: Vec<String> = features
                        .iter()
                        .flat_map(|(name, f)| {
                            test_filters(f).into_iter().map(move |t| (name.clone(), t))
                        })
                        .filter(|(_, filter)| !tests.iter().any(|t| t.contains(filter.as_str())))
                        .map(|(name, filter)| format!("[{name}] {filter}"))
                        .collect();
                    report(
                        empty.is_empty(),
                        ".agent/features/ test filters",
                        if empty.is_empty() {
                            format!("every filter matches at least one of {} tests", tests.len())
                        } else {
                            format!("match nothing: {empty:?}")
                        },
                    );
                    let redundant = redundant_filters(&features, &tests);
                    report(
                        redundant.is_empty(),
                        ".agent/features/ declared filters",
                        if redundant.is_empty() {
                            "every declared filter selects a test no claimed path implies"
                                .to_string()
                        } else {
                            format!("already derived from `files`, so delete them: {redundant:?}")
                        },
                    );
                }
                Err(e) => report(false, "test listing", e),
            }
            // `verify` passes these to `--exact`, which matches the name the
            // test binary lists. A name that resolves to nothing would make a
            // run select nothing and still exit 0.
            match list_scenarios() {
                Ok(listed) => {
                    let mapped = mapped_scenarios(&features);
                    let (ok, detail) = match qualify_scenarios(&mapped, &listed) {
                        Ok(_) => (
                            true,
                            format!("every one of {} names matches a test", mapped.len()),
                        ),
                        Err(e) => (false, e),
                    };
                    report(ok, ".agent/features/ scenarios", detail);
                }
                Err(e) => report(false, "scenario listing", e),
            }
        }
        Err(e) => report(false, ".agent/features/", e),
    }
}

/// The declared filters a claimed path already implies, as `[feature]
/// filter`. A filter a path already implies is one more thing that can drift:
/// `tests` is for the tests no path can imply.
fn redundant_filters(features: &FeatureMap, tests: &[String]) -> Vec<String> {
    let mut redundant: Vec<String> = Vec::new();
    for (name, feature) in features {
        let derived: Vec<String> = feature
            .files
            .iter()
            .flat_map(|entry| claimed_files(entry))
            .filter_map(|file| derived_filter(&file))
            .collect();
        for filter in &feature.tests {
            let mut selected = 0;
            let mut all_covered = true;
            for test in tests {
                if !test.contains(filter.as_str()) {
                    continue;
                }
                selected += 1;
                if !derived.iter().any(|d| test.contains(d.as_str())) {
                    all_covered = false;
                }
            }
            if selected > 0 && all_covered {
                redundant.push(format!("[{name}] {filter}"));
            }
        }
    }
    redundant
}

/// A tool a run can do without: `ok  ` when it is there, `warn` with what it
/// costs when it is not.
fn optional(name: &str, ok: bool, if_ok: &str, if_missing: &str) {
    println!(
        "{} {name}: {}",
        if ok { "ok  " } else { "warn" },
        if ok { if_ok } else { if_missing }
    );
}

fn read_rust_version() -> Result<String, String> {
    let manifest = std::fs::read_to_string(root().join("Cargo.toml")).map_err(|e| e.to_string())?;
    manifest
        .lines()
        .find_map(|line| {
            line.strip_prefix("rust-version = \"")
                .and_then(|r| r.strip_suffix('"'))
        })
        .map(str::to_string)
        .ok_or_else(|| "rust-version missing from Cargo.toml".into())
}

fn version_at_least(installed: &str, required: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter_map(|p| p.parse().ok())
            .take(3)
            .collect()
    };
    parse(installed) >= parse(required)
}

/// The ARCH-045 test that compares each `README.ja.md` marker with the
/// English section it translated. It is ignored, so no gate runs it.
const README_MARKERS: &str = "readme::the_japanese_readme_markers_name_the_current_english";

/// A Japanese README section the English has moved past is a warning, not a
/// failure: a one-line English fix is not blocked on its translation (#85).
fn readme_translation() {
    let output = cargo()
        .args(["test", "--locked", "--quiet"])
        .args(TEST_FEATURES)
        .args(["--test", "architecture", "--", "--ignored", "--exact"])
        .arg(README_MARKERS)
        .current_dir(root())
        .output();
    let lines = match output {
        Ok(output) => readme_lines(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
        Err(error) => vec![format!(
            "warn README.ja.md: could not run {README_MARKERS}: {error}"
        )],
    };
    for line in lines {
        println!("{line}");
    }
}

/// What `doctor` prints for the marker test's run: `ok` when it passed, the
/// stale sections when it named some, else why it did not run.
fn readme_lines(passed: bool, stdout: &str, stderr: &str) -> Vec<String> {
    if passed {
        return vec!["ok   README.ja.md: every section translates the current English".into()];
    }
    let stale = stale_readme_sections(stdout);
    if stale.is_empty() {
        let reason = stderr
            .lines()
            .find(|line| line.starts_with("error"))
            .unwrap_or("it failed without naming a section");
        return vec![format!(
            "warn README.ja.md: {README_MARKERS} did not run: {reason}"
        )];
    }
    let mut lines = vec![format!(
        "warn README.ja.md: {} section(s) behind README.md",
        stale.len()
    )];
    lines.extend(stale.iter().map(|line| format!("     {line}")));
    lines
}

/// The lines the marker test prints, one per stale section.
fn stale_readme_sections(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|line| line.contains("changed since README.ja.md translated it"))
        .collect()
}

/// Every test name in the workspace (`cargo test --workspace -- --list`).
fn list_all_tests() -> Result<Vec<String>, String> {
    let output = run_in_root(
        "cargo",
        &[
            &["test", "--locked", "--quiet", "--workspace"][..],
            &TEST_FEATURES,
            &["--", "--list"],
        ]
        .concat(),
    )?;
    Ok(test_names(&output).into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Found surviving by the branch gate's mutants on #91: nothing held what
    /// a passing marker test prints.
    #[test]
    fn doctor_says_ok_only_when_the_marker_test_passed() {
        assert_eq!(
            readme_lines(true, "", ""),
            ["ok   README.ja.md: every section translates the current English"]
        );
        let stale = "`## Usage` changed since README.ja.md translated it: set its marker";
        assert_eq!(
            readme_lines(false, stale, ""),
            [
                "warn README.ja.md: 1 section(s) behind README.md".to_string(),
                format!("     {stale}"),
            ]
        );
        let missing = readme_lines(false, "", "error: no test target named `architecture`");
        assert_eq!(missing.len(), 1);
        assert!(
            missing[0].starts_with("warn README.ja.md:")
                && missing[0].ends_with("did not run: error: no test target named `architecture`"),
            "{missing:?}"
        );
    }

    #[test]
    fn doctor_lists_each_stale_readme_section_from_the_marker_test() {
        let output = "\
running 1 test
test readme::the_japanese_readme_markers_name_the_current_english ... FAILED

failures:

---- readme::the_japanese_readme_markers_name_the_current_english stdout ----

thread 'readme::the_japanese_readme_markers_name_the_current_english' panicked at tests/architecture/readme.rs:150:5:
`## Usage` changed since README.ja.md translated it: update the translation, then set its marker to `<!-- en: 0a1b2c3d4e5f -->`
`### TUI` changed since README.ja.md translated it: update the translation, then set its marker to `<!-- en: 111111111111 -->`
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
";

        assert_eq!(
            stale_readme_sections(output),
            [
                "`## Usage` changed since README.ja.md translated it: update the translation, then set its marker to `<!-- en: 0a1b2c3d4e5f -->`",
                "`### TUI` changed since README.ja.md translated it: update the translation, then set its marker to `<!-- en: 111111111111 -->`",
            ]
        );
        assert!(stale_readme_sections("test result: ok. 1 passed").is_empty());
    }
}
