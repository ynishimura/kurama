//! `cargo xtask branch-check`: what a push of a branch waits for on this
//! machine, and the lock that turns the integration gate into a queue.
//!
//! The static checks and the architecture rules answer in seconds, and a change
//! that breaks one is not worth a run on GitHub. The tests are run by the checks
//! of the pull request (`pr.yml`), split across runners, in two minutes: this
//! machine is shared by the sessions that work on it and takes longer for the
//! tests of one feature. Those runners are Ubuntu, so code for macOS alone is
//! tested here. Mutation testing is `cargo xtask mutate`, run when
//! asked for (the `mutants` label on a pull request). The heavy gate
//! (`cargo xtask check`) runs in CI after every merge and before a release, and
//! on the push of its tag from `main`; `wait_for_gate_lock` is what makes two of
//! those queue instead of competing for one CPU and one disk.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::{DuckDb, Gate, compute_impact, default_base, git, root};

const USAGE: &str = "\
usage: cargo xtask branch-check [--base REF]

What the pre-push hook (`lefthook.yml`) runs for a push from any branch but
`main`:

  1. the static checks every checking command runs first (cargo fmt --check,
     cargo clippy -D warnings, cargo machete)
  2. the `cargo xtask verify-real` evidence of every feature changed since REF
     that has a probe: stale evidence only warns, as it is taken against real
     services, which a push may not reach
  3. cargo test --locked --features test-fakes --test architecture
  4. on a Mac, cargo test --locked --features test-fakes --lib, where a changed
     file under src/ has code for macOS alone (it names `target_os`)

The checks of the pull request (`pr.yml`) run the tests, the cases and the
scenarios, on Ubuntu; `cargo xtask verify affected` runs the scenarios of this
branch here.
Mutation testing is `cargo xtask mutate`, which no gate runs: the `mutants` label
on a pull request runs it in CI. `cargo xtask check` -- every test and the
scenario coverage -- runs in CI (`ci.yml`) after every merge and before a
release, and `lefthook.yml` runs it for the push of the tag from `main`.
";

/// How long a waiting `check` sleeps between two attempts at the lock.
const POLL: Duration = Duration::from_secs(2);

/// The lock file, in the directory every worktree of the clone shares.
const GATE_LOCK: &str = "kurama-xtask-check.lock";

#[derive(Debug, PartialEq)]
enum Request {
    Help,
    Run { base: Option<String> },
}

pub fn branch_check(args: &[String]) -> Result<(), String> {
    let base = match parse(args)? {
        Request::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        Request::Run { base } => base.unwrap_or_else(default_base),
    };
    refuse_a_foreign_target_dir()?;
    let impact = compute_impact(&base)?;
    eprintln!(
        "==> branch-check against {base}: {}",
        impact.features.join(", ")
    );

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

    gates.push(Gate {
        name: "architecture".into(),
        ok: run_tests("architecture", &["--test", "architecture"])?,
        detail: "every rule of tests/architecture".into(),
    });
    gates.push(
        if cfg!(target_os = "macos") && has_code_for_macos_alone(&impact.changed_files) {
            Gate {
                name: "tests".into(),
                ok: run_tests("tests", &["--lib"])?,
                detail: "the unit tests, for a changed file with code for macOS alone".into(),
            }
        } else {
            Gate::not_run(
                "tests",
                "the checks of the pull request run them, on Ubuntu",
            )
        },
    );
    finish(&gates)
}

/// Whether one of the `changed` files of the program holds code that is built on
/// macOS alone, which no runner of a pull request compiles.
fn has_code_for_macos_alone(changed: &[String]) -> bool {
    let sources = changed.iter().filter(|path| path.starts_with("src/"));
    // A deleted file has none.
    let mut texts = sources.filter_map(|path| std::fs::read_to_string(root().join(path)).ok());
    texts.any(|text| text.contains(r#"target_os = "macos""#))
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
    let mut rest = args.iter().map(String::as_str);
    while let Some(arg) = rest.next() {
        match arg {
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
    Ok(Request::Run { base })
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

fn run_tests(step: &str, target: &[&str]) -> Result<bool, String> {
    let features = DuckDb::Prebuilt.test_features();
    let args = [&["test", "--locked"], features, target].concat();
    eprintln!("==> {step}: cargo {}", args.join(" "));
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
    fn branch_check_takes_an_optional_base() {
        assert_eq!(parse(&[]).unwrap(), Request::Run { base: None });
        assert_eq!(
            parse(&args(&["--base", "main"])).unwrap(),
            Request::Run {
                base: Some("main".into())
            }
        );
        assert_eq!(parse(&args(&["--help"])).unwrap(), Request::Help);
        assert!(parse(&args(&["--base"])).is_err());
        for refused in ["affected", "--quick"] {
            assert!(parse(&args(&[refused])).is_err(), "{refused}");
        }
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

    /// The keychain is the one: a pull request builds neither it nor its tests.
    #[test]
    fn a_change_of_code_for_macos_alone_is_seen() {
        for (path, expected) in [
            ("src/adapters/keychain.rs", true),
            ("src/adapters/keychain_tests.rs", true),
            ("src/lib.rs", false),
            ("src/deleted.rs", false),
            ("tests/support/mod.rs", false),
        ] {
            let changed = ["README.md".to_owned(), path.to_owned()];
            assert_eq!(has_code_for_macos_alone(&changed), expected, "{path}");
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
    #[test]
    fn a_push_from_a_feature_branch_runs_the_branch_gate() {
        for branch in ["feat/53-two-stage-gate", "dev"] {
            let gate = gate_for_branch(branch);
            assert!(
                gate.contains("cargo xtask branch-check"),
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
