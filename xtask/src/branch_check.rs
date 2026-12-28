//! `cargo xtask branch-check`: the branch half of the two-stage gate, and the
//! lock that turns the integration half into a queue.
//!
//! The heavy gate (`cargo xtask check`) compiles the workspace, runs every test
//! and sweeps `target/`. Charging it to every push means N parallel branches
//! pay for the same answer N times, on one CPU and one disk. What a branch can
//! answer alone is smaller: the architecture rules, the tests of the features
//! it changed and the scenarios `impact` selects. That is `branch-check`.
//! `lefthook.yml` runs it without step 4 (`--quick`) for a push from any branch
//! but `main`. All of it is the author's, before the pull request: the checks of
//! a pull request run few scenarios, on Ubuntu. Mutation testing is
//! `cargo xtask mutate`, run when asked for (the `mutants` label on a pull
//! request), not part of any gate. The full gate runs in CI after every merge
//! and before a release, and on the push of its tag from `main`; `wait_for_gate_lock` is what makes
//! two of those queue instead of competing. `wait_for_branch_slot` does the same for `branch-check` with
//! N slots rather than one: four gates at once pushed a 12-core machine to a
//! load of 40-50 and PTY scenarios past their deadline.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::{DuckDb, Gate, compute_impact, default_base, git, root};

const USAGE: &str = "\
usage: cargo xtask branch-check [--quick] [--base REF]

The gate a feature branch runs, in this order. A failed static check ends it,
and the scenarios run only when everything before them passed:

  1. the static checks every checking command runs first (cargo fmt --check,
     cargo clippy -D warnings, cargo machete); the `cargo xtask verify-real`
     evidence of every changed feature with a probe is read too, and stale
     evidence only warns: it is taken against real services, which a push
     may not reach
  2. cargo test --locked --workspace --features test-fakes --test architecture,
     every rule: no filter selects one, whatever feature broke it
  3. cargo test --locked --workspace --features test-fakes with every test
     target but those of steps 2 and 4 -- <filters>, linking the DuckDB library
     scripts/dev-analytics.sh pins; then the tests of the scenario harness
     (support::) and the doctests, which step 4 does not run
  4. cargo xtask verify affected

--quick stops after step 3, and runs nothing for a tree that the whole gate
passed: a commit with nothing beside it, which began at the same commit of the
base. The pre-push hook (`lefthook.yml`) runs that for a push from any branch
but `main`. Run every step before the pull request: its
checks on GitHub run few of the scenarios, on Ubuntu. Mutation testing is
`cargo xtask mutate`, which no gate runs: the `mutants` label on a pull request
runs it in CI.

The filters and the scenarios come from `cargo xtask impact --base REF`, so
what runs is what this branch changed. `cargo xtask check` -- every test and the
scenario coverage -- runs in CI (`ci.yml`) after every merge and before a release, and
`lefthook.yml` runs it for the push of the tag from `main`.

At most KURAMA_XTASK_GATE_SLOTS (default 2) branch-checks of this clone run at
once, the static checks included; another one waits for a slot and says which
processes and worktrees hold them.
";

/// How long a waiting `check` sleeps between two attempts at the lock.
const POLL: Duration = Duration::from_secs(2);

/// The lock file, in the directory every worktree of the clone shares.
const GATE_LOCK: &str = "kurama-xtask-check.lock";

/// The prefix of the `branch-check` slot files, next to `GATE_LOCK`.
const SLOT_LOCK: &str = "kurama-xtask-branch-check";

/// How many `branch-check` runs go at once unless `SLOTS_VARIABLE` says.
const DEFAULT_SLOTS: usize = 2;

const SLOTS_VARIABLE: &str = "KURAMA_XTASK_GATE_SLOTS";

#[derive(Debug, PartialEq)]
enum Request {
    Help,
    Run { base: Option<String>, depth: Depth },
}

/// How far a run goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Depth {
    /// Steps 1 to 3, for the pre-push hook: nothing outside the machine,
    /// minutes rather than tens of minutes.
    Quick,
    /// Every step, before the pull request.
    Full,
}

pub fn branch_check(args: &[String]) -> Result<(), String> {
    let (base, depth) = match parse(args)? {
        Request::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        Request::Run { base, depth } => (base.unwrap_or_else(default_base), depth),
    };
    refuse_a_foreign_target_dir()?;
    let impact = compute_impact(&base)?;
    let mut selected = impact.features.clone();
    selected.extend(impact.dependent_features.clone());
    let scope = if selected.is_empty() {
        "no feature".to_string()
    } else {
        selected.join(", ")
    };
    eprintln!("==> branch-check against {base}: {scope}");

    // 1. Format, clippy and unused dependencies ran before this function
    //    (`main.rs`'s prelude); they are listed first in the summary.
    let mut gates: Vec<Gate> = crate::static_checks::results();

    // Real-environment evidence for the features this branch changed. It
    // reads files only, so it runs before anything is built, and it only
    // warns: the evidence is taken against real services, which an agent's
    // push may not reach.
    let real = crate::load_features()
        .and_then(|features| crate::verify_real::gate(&features, &impact.features));
    if let Err(problems) = &real {
        eprintln!("{problems}");
    }
    gates.push(real_evidence_gate(real));

    // 2. The architecture rules. They read the whole tree, so no feature's
    //    filters name them.
    let args = test_args(&["--test", "architecture"], &[]);
    eprintln!("==> architecture: cargo {}", args.join(" "));
    let ok = run_cargo(&args)?;
    gates.push(Gate {
        name: "architecture".into(),
        ok,
        detail: "every rule of tests/architecture".into(),
    });

    // 3. The unit and integration tests of every affected feature.
    if impact.test_filters.is_empty() {
        gates.push(Gate::not_run(
            "tests",
            "no feature owns a changed file, so no filter selects a test",
        ));
    } else {
        let targets = targets_beside_the_other_steps()?;
        let harness = ["--test".to_owned(), "scenarios".to_owned()];
        for (name, targets, filters) in [
            ("tests", &targets[..], &impact.test_filters[..]),
            ("harness", &harness, &["support::".to_owned()]),
            ("doctests", &["--doc".to_owned()], &impact.test_filters),
        ] {
            let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
            let args = test_args(&targets, filters);
            eprintln!("==> {name}: cargo {}", args.join(" "));
            let ok = run_cargo(&args)?;
            gates.push(Gate {
                name: name.into(),
                ok,
                detail: filters.join(" "),
            });
        }
    }

    // 4. The runtime scenarios `impact` selects.
    let scenarios = scenarios_not_run(depth, &gates).unwrap_or_else(|| Gate {
        name: "scenarios".into(),
        ok: crate::verify_against(Some("affected"), &base).is_ok(),
        detail: format!("affected ({scope})"),
    });
    gates.push(scenarios);

    finish(&gates)?;
    // An edit, a commit or another run since this one began makes it an answer
    // about no tree.
    match committed_tree(&base) {
        Some(tree) if depth == Depth::Full && recorded() == running(&tree) => {
            record(&format!("passed {tree}"))
        }
        _ => Ok(()),
    }
}

/// What a run begins with.
#[derive(Debug, PartialEq, Eq)]
pub enum Begun {
    /// `--quick` on a tree that the whole gate passed: the answer is known, and
    /// a push after the gate waits for nothing.
    HasPassed,
    Runs,
}

/// Begin the run of `args`, before the static checks. A whole run takes back
/// what an earlier one found, and names the tree that its answer is about.
pub fn begin(args: &[String]) -> Begun {
    let Ok(Request::Run { base, depth }) = parse(args) else {
        return Begun::Runs;
    };
    let tree = committed_tree(&base.unwrap_or_else(default_base));
    match (depth, tree) {
        (Depth::Quick, Some(tree)) if recorded() == format!("passed {tree}") => {
            eprintln!("==> branch-check: the whole gate passed on this tree; --quick runs nothing");
            return Begun::HasPassed;
        }
        (Depth::Quick, _) => {}
        (Depth::Full, tree) => {
            if let Err(error) = record(&running(&tree.unwrap_or_default())) {
                eprintln!("warning: a pass of this run will not be known to --quick: {error}");
            }
        }
    }
    Begun::Runs
}

/// What the gate judges, as one line: the tree of `HEAD` and the commit it left
/// `base` at, which decides what is affected. None where the worktree holds
/// anything else.
fn committed_tree(base: &str) -> Option<String> {
    let is_clean = git(&["status", "--porcelain", "--untracked-files=normal"])
        .ok()?
        .trim()
        .is_empty();
    let tree = git(&["rev-parse", "HEAD^{tree}"]).ok()?;
    let start = git(&["merge-base", base, "HEAD"]).ok()?;
    is_clean.then(|| format!("{} since {}", tree.trim(), start.trim()))
}

/// The last whole run of this worktree: `running` with the process or `passed`,
/// and its tree.
fn record_file() -> PathBuf {
    crate::agent_dir().join("branch-check-run")
}

/// This run in the record: a second run in the same worktree writes another.
fn running(tree: &str) -> String {
    format!("running {} {tree}", std::process::id())
}

fn recorded() -> String {
    std::fs::read_to_string(record_file()).unwrap_or_default()
}

fn record(run: &str) -> Result<(), String> {
    let path = record_file();
    std::fs::create_dir_all(crate::agent_dir())
        .and_then(|()| std::fs::write(&path, run))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The test targets of step 3: step 2 runs every architecture rule, and step 4
/// the scenarios, whose names the filters match too. `--bins` would start the
/// fuzz targets as well, `test = false` or not, with the filters for inputs.
fn targets_beside_the_other_steps() -> Result<Vec<String>, String> {
    let mut targets = ["--exclude", "kurama-fuzz", "--lib", "--bins"]
        .map(String::from)
        .to_vec();
    for dir in ["tests", "xtask/tests"] {
        let dir = root().join(dir);
        let entries = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut names: Vec<String> = entries
            .filter_map(|entry| target_name(&entry.ok()?.path()))
            .filter(|name| !["architecture", "cases", "scenarios"].contains(&name.as_str()))
            .collect();
        names.sort();
        targets.extend(names.into_iter().flat_map(|name| ["--test".into(), name]));
    }
    Ok(targets)
}

/// The name cargo gives a file or a directory of `tests/`.
fn target_name(path: &Path) -> Option<String> {
    let is_target = path.extension().is_some_and(|extension| extension == "rs")
        || path.join("main.rs").is_file();
    is_target.then(|| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into()
    })
}

/// Step 4 where it is left out, with the reason.
fn scenarios_not_run(depth: Depth, gates: &[Gate]) -> Option<Gate> {
    let reason = if depth == Depth::Quick {
        "--quick leaves them out: run `cargo xtask branch-check` before the pull request"
    } else if gates.iter().any(|gate| !gate.ok) {
        "a step before them failed"
    } else {
        return None;
    };
    Some(Gate::not_run("scenarios", reason))
}

fn finish(gates: &[Gate]) -> Result<(), String> {
    eprint!("{}", render_summary(gates));
    if gates.iter().all(|gate| gate.ok) {
        Ok(())
    } else {
        Err("branch-check failed; see the output above".into())
    }
}

/// The evidence gate's line: fresh evidence passes, anything else warns with
/// its first problem (the run printed them all).
fn real_evidence_gate(real: Result<String, String>) -> Gate {
    match real {
        Ok(summary) => Gate {
            name: "real-verification".into(),
            ok: true,
            detail: summary,
        },
        Err(problems) => Gate::warning(
            "real-verification",
            problems.lines().next().unwrap_or_default(),
        ),
    }
}

/// Refuses a `CARGO_TARGET_DIR` outside this worktree. Cargo names a
/// workspace crate's artifacts without its path and judges them fresh by
/// modification time, so two worktrees sharing one target directory take each
/// other's builds: measured on 2026-09-23, a worktree listed and ran a test
/// that only the other worktree's source had. A gate that passes on another
/// branch's code has verified nothing.
pub(crate) fn refuse_a_foreign_target_dir() -> Result<(), String> {
    match foreign_target_dir(std::env::var_os("CARGO_TARGET_DIR").as_deref(), &root()) {
        Some(problem) => Err(problem),
        None => Ok(()),
    }
}

fn foreign_target_dir(value: Option<&std::ffi::OsStr>, root: &Path) -> Option<String> {
    let dir = Path::new(value?);
    if dir.as_os_str().is_empty() || dir.is_relative() || dir.starts_with(root) {
        return None;
    }
    Some(format!(
        "CARGO_TARGET_DIR={} is outside this worktree ({}); worktrees that share a target \
         directory run each other's builds, so a gate there checks another branch's code. \
         Unset it for the gate",
        dir.display(),
        root.display()
    ))
}

fn parse(args: &[String]) -> Result<Request, String> {
    let mut base = None;
    let mut depth = Depth::Full;
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        match arg {
            "--quick" => depth = Depth::Quick,
            "--base" => {
                base = Some(
                    rest.next()
                        .ok_or_else(|| format!("--base needs a value\n\n{USAGE}"))?
                        .to_string(),
                )
            }
            "--help" | "-h" => return Ok(Request::Help),
            other => return Err(format!("unknown argument `{other}`\n\n{USAGE}")),
        }
    }
    Ok(Request::Run { base, depth })
}

/// `--workspace`: some of the filters a feature declares name tests of the
/// xtask package (`conflicts::`, `impact_`), which the default package
/// selection leaves out. `target` limits the run to one test binary.
fn test_args(target: &[&str], filters: &[String]) -> Vec<String> {
    let mut args: Vec<String> = ["test", "--locked", "--workspace"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    args.extend(
        DuckDb::Prebuilt
            .test_features()
            .iter()
            .chain(target)
            .map(|arg| arg.to_string()),
    );
    args.push("--".to_string());
    args.extend(filters.iter().cloned());
    args
}

fn render_summary(gates: &[Gate]) -> String {
    let mut out = String::from("==> branch-check summary\n");
    for gate in gates {
        let detail = gate
            .detail
            .strip_prefix("NOT_RUN: ")
            .or_else(|| gate.detail.strip_prefix("WARN: "))
            .unwrap_or(&gate.detail);
        out.push_str(&format!(
            "    {:<10} {:<8} {detail}\n",
            gate.name,
            gate.result()
        ));
    }
    out
}

fn run_cargo(args: &[String]) -> Result<bool, String> {
    DuckDb::Prebuilt
        .cargo()?
        .args(args)
        .current_dir(root())
        .status()
        .map(|status| status.success())
        .map_err(|error| format!("cargo: {error}"))
}

// ---------------------------------------------------------------------------
// the integration-side queue
// ---------------------------------------------------------------------------

/// Held for as long as one `cargo xtask check` runs. Dropping it lets the next
/// one start.
pub struct GateLock {
    path: PathBuf,
}

impl Drop for GateLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Takes the gate lock, waiting for whoever holds it. Two `check` runs at once
/// take longer than the same two in sequence: both compile the workspace, and
/// DuckDB is built from source.
pub fn wait_for_gate_lock() -> Result<GateLock, String> {
    let path = gate_lock_path()?;
    let mut announced = false;
    loop {
        if let Some(lock) = take_lock(&path, std::process::id())? {
            if announced {
                eprintln!("==> gate: the other check finished");
            }
            return Ok(lock);
        }
        if !announced {
            eprintln!(
                "==> gate: another `cargo xtask check` is running; waiting for {}",
                path.display()
            );
            announced = true;
        }
        std::thread::sleep(POLL);
    }
}

/// The git *common* directory: the one every linked worktree of the clone
/// shares. `target/` is per worktree, and a lock there would let two worktrees
/// compile at the same time, which is what the queue exists to stop.
fn gate_lock_path() -> Result<PathBuf, String> {
    Ok(common_dir()?.join(GATE_LOCK))
}

fn common_dir() -> Result<PathBuf, String> {
    let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Ok(PathBuf::from(common.trim()))
}

/// Takes one of the `branch-check` slots, waiting while every one is held.
/// The same lock files as `check`'s, N of them: the gate's static checks,
/// tests and scenarios all run inside the slot.
pub fn wait_for_branch_slot() -> Result<GateLock, String> {
    let slots = slot_count(std::env::var(SLOTS_VARIABLE).ok().as_deref())?;
    let paths = slot_paths(&common_dir()?, slots);
    let mut announced = false;
    loop {
        if let Some(lock) = take_slot(&paths, std::process::id())? {
            if announced {
                eprintln!("==> gate: a branch-check slot is free");
            }
            return Ok(lock);
        }
        if !announced {
            eprintln!("{}", waiting_line(&paths));
            announced = true;
        }
        std::thread::sleep(POLL);
    }
}

fn slot_count(value: Option<&str>) -> Result<usize, String> {
    match value {
        None | Some("") => Ok(DEFAULT_SLOTS),
        Some(value) => value
            .parse()
            .ok()
            .filter(|slots| *slots > 0)
            .ok_or_else(|| format!("{SLOTS_VARIABLE}={value} is not a number of slots above 0")),
    }
}

fn slot_paths(common: &Path, slots: usize) -> Vec<PathBuf> {
    (1..=slots)
        .map(|slot| common.join(format!("{SLOT_LOCK}.{slot}.lock")))
        .collect()
}

fn take_slot(paths: &[PathBuf], pid: u32) -> Result<Option<GateLock>, String> {
    for path in paths {
        if let Some(lock) = take_lock(path, pid)? {
            return Ok(Some(lock));
        }
    }
    Ok(None)
}

/// Who holds the slots, read from what each lock file says: the process and
/// the worktree it gates.
fn waiting_line(paths: &[PathBuf]) -> String {
    let holders: Vec<String> = paths
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| match text.trim().split_once(' ') {
            Some((pid, worktree)) => format!("pid {pid} in {worktree}"),
            None => format!("pid {}", text.trim()),
        })
        .collect();
    format!(
        "==> gate: all {} branch-check slots are taken ({}); waiting for one \
         ({SLOTS_VARIABLE} sets how many)",
        paths.len(),
        holders.join("; ")
    )
}

/// `Ok(None)` means a running process holds the lock. Creating the file is the
/// atomic step, so two callers that race it cannot both win.
fn take_lock(path: &Path, pid: u32) -> Result<Option<GateLock>, String> {
    // Two rounds: one to create the lock, one more after a lock left behind by
    // a process that no longer exists was cleared.
    for _ in 0..2 {
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
        {
            Ok(mut file) => {
                write!(file, "{pid} {}", root().display())
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                return Ok(Some(GateLock {
                    path: path.to_path_buf(),
                }));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                match holder(path) {
                    Some(holder) if is_running(holder) => return Ok(None),
                    // A gate stopped with Ctrl-C never ran its `Drop`, and a
                    // lock nobody holds is not a queue but a deadlock.
                    _ => std::fs::remove_file(path)
                        .map_err(|error| format!("{}: {error}", path.display()))?,
                }
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
    Ok(None)
}

fn holder(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// `kill -0`: the signal that only asks whether the process is there. Its
/// output is captured, because "no such process" is this function's answer and
/// not something the gate has to say out loud.
fn is_running(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    fn temp_path(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("kurama-branch-check-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn branch_check_takes_an_optional_base_and_quick() {
        assert_eq!(
            parse(&[]).unwrap(),
            Request::Run {
                base: None,
                depth: Depth::Full
            }
        );
        assert_eq!(
            parse(&args(&["--base", "main"])).unwrap(),
            Request::Run {
                base: Some("main".into()),
                depth: Depth::Full
            }
        );
        assert_eq!(
            parse(&args(&["--quick", "--base", "main"])).unwrap(),
            Request::Run {
                base: Some("main".into()),
                depth: Depth::Quick
            }
        );
        assert_eq!(parse(&args(&["--help"])).unwrap(), Request::Help);
        assert!(parse(&args(&["--base"])).is_err());
        assert!(parse(&args(&["affected"])).is_err());
    }

    /// A failed gate fails the run, a warning or a step that did not run
    /// does not: found surviving by the branch gate's mutants on #90.
    #[test]
    fn branch_check_fails_only_when_a_gate_failed() {
        let passed = Gate {
            name: "tests".into(),
            ok: true,
            detail: "conflicts::".into(),
        };
        let quiet = [
            passed.clone(),
            Gate::warning("real-verification", "database: evidence is stale"),
            Gate::not_run("scenarios", "a test failed"),
        ];
        assert_eq!(finish(&quiet), Ok(()));

        let failed = Gate {
            name: "scenarios".into(),
            ok: false,
            detail: "affected".into(),
        };
        assert!(finish(&[passed, failed]).is_err());
    }

    /// Stale or missing real-environment evidence is reported, not a failure:
    /// it is taken against real services, which a push may not reach.
    #[test]
    fn stale_real_evidence_warns_without_failing_the_gate() {
        let gate = real_evidence_gate(Err("database: evidence is stale\nsecond line".into()));

        assert!(gate.ok);
        assert_eq!(gate.result(), "WARN");
        let summary = render_summary(&[gate]);
        assert!(summary.contains("real-verification WARN"), "{summary}");
        assert!(summary.contains("database: evidence is stale"), "{summary}");
        assert!(!summary.contains("WARN: database"), "{summary}");

        let fresh = real_evidence_gate(Ok("database: verified".into()));
        assert_eq!(fresh.result(), "pass");
    }

    /// The filters a feature declares name tests of the xtask package too, and
    /// the default package selection never runs those.
    #[test]
    fn the_test_step_runs_the_whole_workspace_with_the_impact_filters() {
        let args = test_args(&[], &["conflicts::".to_string(), "impact_".to_string()]);

        assert_eq!(
            args,
            [
                "test",
                "--locked",
                "--workspace",
                "--features",
                "test-fakes",
                "--",
                "conflicts::",
                "impact_",
            ]
        );
    }

    /// A rule that only `check` ran was broken on `main` for a day: nothing a
    /// pull request passes had named it.
    #[test]
    fn the_architecture_step_runs_every_rule() {
        let args = test_args(&["--test", "architecture"], &[]);

        let (flags, filters) = args.split_at(args.iter().position(|arg| arg == "--").unwrap());
        assert!(flags.ends_with(&["--test".into(), "architecture".into()]));
        assert_eq!(filters, ["--"]);
    }

    /// A scenario runs once: the filters name it as well as `verify affected`.
    #[test]
    fn the_test_step_leaves_out_what_the_other_steps_run() {
        let targets = targets_beside_the_other_steps().unwrap();
        assert_eq!(targets[..2], ["--exclude", "kurama-fuzz"]);
        for (target, runs) in [
            ("--lib", true),
            ("--bins", true),
            ("config_test", true),
            ("real_db", true),
            ("branch_check", true),
            ("support", false),
            ("architecture", false),
            ("cases", false),
            ("scenarios", false),
        ] {
            assert_eq!(targets.contains(&target.to_owned()), runs, "{target}");
        }
    }

    #[test]
    fn a_skipped_step_is_not_reported_as_a_pass() {
        let gates = vec![
            Gate {
                name: "tests".into(),
                ok: true,
                detail: "conflicts::".into(),
            },
            Gate::not_run(
                "scenarios",
                "no feature owns a changed file, so no scenario is selected",
            ),
        ];

        let summary = render_summary(&gates);

        assert!(summary.contains("tests      pass"), "{summary}");
        assert!(summary.contains("scenarios  NOT_RUN"), "{summary}");
        assert!(
            summary.contains("no feature owns a changed file"),
            "{summary}"
        );
        assert!(!summary.contains("NOT_RUN: no"), "{summary}");
    }

    /// Neither way of leaving the scenarios out is silent.
    #[test]
    fn the_summary_says_why_the_scenarios_did_not_run() {
        let ended = |ok| Gate {
            name: "tests".into(),
            ok,
            detail: "conflicts::".into(),
        };
        let line = |depth, gates: &[Gate]| {
            scenarios_not_run(depth, gates).map(|gate| render_summary(&[gate]))
        };

        let quick = line(Depth::Quick, &[ended(true)]).unwrap();
        assert!(quick.contains("scenarios  NOT_RUN  --quick"), "{quick}");
        let failed = line(Depth::Full, &[ended(false)]).unwrap();
        assert!(failed.contains("scenarios  NOT_RUN  a step"), "{failed}");
        assert_eq!(line(Depth::Full, &[ended(true)]), None);
    }

    /// Two `check` runs must not compile at the same time. The second caller
    /// here is a second thread, which reaches the lock file exactly the way a
    /// second process does: nothing about it lives in this process.
    #[test]
    fn a_second_check_waits_until_the_first_one_releases_the_lock() {
        let path = temp_path("queue");

        let first = take_lock(&path, std::process::id())
            .unwrap()
            .expect("the first run takes the lock");
        let while_held = std::thread::scope(|scope| {
            scope
                .spawn(|| take_lock(&path, std::process::id()).unwrap().is_some())
                .join()
                .unwrap()
        });
        drop(first);
        let after_release = take_lock(&path, std::process::id()).unwrap();

        assert!(
            !while_held,
            "a second check started while the first held it"
        );
        assert!(
            after_release.is_some(),
            "the lock outlived the run that took it"
        );
    }

    /// A gate stopped with Ctrl-C never runs `Drop`; a lock nobody holds would
    /// otherwise queue every later run behind a process that is gone.
    #[test]
    fn a_lock_left_by_a_dead_process_is_taken_over() {
        let path = temp_path("stale");
        // Above the pid range macOS hands out, so no process can hold it.
        std::fs::write(&path, "999999").unwrap();

        let taken = take_lock(&path, std::process::id()).unwrap();

        assert!(taken.is_some(), "a lock with no live holder is not a queue");
        assert_eq!(holder(&path), Some(std::process::id()));
    }

    /// Two slots held, a third `branch-check` waits, and what it prints names
    /// the process and the worktree behind each slot.
    #[test]
    fn a_third_branch_check_waits_and_names_who_holds_the_slots() {
        let dir = std::env::temp_dir().join(format!("kurama-slots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = slot_paths(&dir, 2);
        for path in &paths {
            let _ = std::fs::remove_file(path);
        }

        let first = take_slot(&paths, std::process::id()).unwrap();
        let second = take_slot(&paths, std::process::id()).unwrap();
        let third = take_slot(&paths, std::process::id()).unwrap();
        let line = waiting_line(&paths);

        assert!(first.is_some() && second.is_some());
        assert!(third.is_none(), "a third run took a slot");
        let pid = std::process::id().to_string();
        let expected = format!("pid {pid} in {}", root().display());
        assert_eq!(line.matches(&expected).count(), 2, "{line}");
        assert!(line.contains("all 2 branch-check slots"), "{line}");
        drop(first);
        assert!(take_slot(&paths, std::process::id()).unwrap().is_some());
        drop(second);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn two_slots_unless_the_variable_says_otherwise() {
        assert_eq!(slot_count(None).unwrap(), 2);
        assert_eq!(slot_count(Some("")).unwrap(), 2);
        assert_eq!(slot_count(Some("3")).unwrap(), 3);
        assert!(slot_count(Some("0")).is_err());
        assert!(slot_count(Some("many")).is_err());
        assert_eq!(
            slot_paths(Path::new("/g"), 2),
            [
                PathBuf::from("/g/kurama-xtask-branch-check.1.lock"),
                PathBuf::from("/g/kurama-xtask-branch-check.2.lock"),
            ]
        );
    }

    /// `target/` is per worktree, so a lock there would serialize nothing.
    #[test]
    fn the_gate_lock_is_shared_by_every_worktree_of_the_clone() {
        let path = gate_lock_path().unwrap();
        let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).unwrap();

        assert_eq!(path.parent().unwrap(), Path::new(common.trim()));
        assert!(!path.starts_with(root().join("target")), "{path:?}");
    }

    // -----------------------------------------------------------------------
    // the pre-push hook
    // -----------------------------------------------------------------------

    /// The one-line shell script `lefthook.yml` runs before a push.
    fn pre_push_gate_script() -> String {
        let leftover = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../lefthook.yml"));
        let line = leftover
            .lines()
            .find(|line| line.contains("run:") && line.contains("xtask branch-check"))
            .expect("lefthook.yml runs branch-check before a push");
        let (_, script) = line.split_once("run:").unwrap();
        script.trim().trim_matches('\'').to_string()
    }

    /// Runs that script with `git` and `mise` replaced by shell functions, so
    /// the branch it reads is the one under test and the gate it picks is only
    /// printed. Functions, not stub files: on Linux a file this process has
    /// just written can fail to run with "Text file busy" while another test
    /// is forking, which left the output empty now and then.
    fn gate_for_branch(branch: &str) -> String {
        let stubs = r#"git() { [ "$1 $2 $3" = "rev-parse --abbrev-ref HEAD" ] && echo "$STUB_BRANCH"; }; mise() { echo "$@"; }; "#;
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("{stubs}{}", pre_push_gate_script()))
            .env("PATH", "/usr/bin:/bin")
            .env("STUB_BRANCH", branch)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn a_push_from_the_integration_branch_runs_the_full_gate() {
        let gate = gate_for_branch("main");
        assert!(gate.contains("cargo xtask check"), "{gate}");
        assert!(!gate.contains("branch-check"), "{gate}");
    }

    /// `dev` is no longer an integration branch: a push from it is a feature
    /// branch's.
    /// The hook runs the quick gate: the author runs the scenarios before the
    /// pull request.
    #[test]
    fn a_push_from_a_feature_branch_runs_the_quick_branch_gate() {
        for branch in ["feat/53-two-stage-gate", "dev"] {
            let gate = gate_for_branch(branch);
            assert!(
                gate.contains("cargo xtask branch-check --quick"),
                "{branch}: {gate}"
            );
        }
    }

    #[test]
    fn a_target_dir_outside_the_worktree_stops_the_gate() {
        let root = Path::new("/w/kurama-87");
        let outside = std::ffi::OsStr::new("/w/shared-target");

        let problem = foreign_target_dir(Some(outside), root).expect("refused");

        assert!(problem.contains("/w/shared-target"), "{problem}");
        assert!(problem.contains("another branch's code"), "{problem}");
        for fine in ["/w/kurama-87/target", "target", ""] {
            assert_eq!(
                foreign_target_dir(Some(std::ffi::OsStr::new(fine)), root),
                None,
                "{fine}"
            );
        }
        assert_eq!(foreign_target_dir(None, root), None);
    }
}
