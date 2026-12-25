//! The xtask paths that read GitHub or make a worktree, run as the binary
//! against `tests/fakes/gh` and a scratch git repository: the commands that
//! judge an issue body (`issue-check`, `conflicts`), and
//! `worktree add` and `remove`. The fake answers `gh issue view` from the
//! issues each test writes.

use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

mod support;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Sandbox {
    dir: PathBuf,
    repo: PathBuf,
    issues: PathBuf,
    log: PathBuf,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn git(repo: &Path, args: &[&str]) -> String {
    let output = support::git(repo).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A git hook exports the repository it runs for. A test started from the
/// pre-push hook inherits it, and a scratch `git init` then re-initialised
/// the real repository as bare (#73).
#[test]
fn github_scratch_git_and_xtask_ignore_the_repository_a_hook_names() {
    for command in [
        support::git(Path::new("/scratch/repo")),
        support::xtask(Path::new("/scratch")),
    ] {
        let removed: Vec<String> = command
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        ] {
            assert!(
                removed.iter().any(|removed| removed == name),
                "{name} reaches {:?}: {removed:?}",
                command.get_program()
            );
        }
    }
}

/// A repository with one commit on `main`, and the `issues` the fake gh answers with.
fn sandbox(issues: Value) -> Sandbox {
    let dir = std::env::temp_dir().join(format!(
        "xtask-github-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "scratch\n").unwrap();
    // As in this repository: the configuration a worktree gets is ignored.
    std::fs::write(repo.join(".gitignore"), "/.kurama/\n/target/\n").unwrap();
    git(&repo, &["add", "README.md", ".gitignore"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "start",
        ],
    );
    let issues_file = dir.join("issues.json");
    std::fs::write(&issues_file, issues.to_string()).unwrap();
    Sandbox {
        log: dir.join("gh.log"),
        dir,
        repo,
        issues: issues_file,
    }
}

fn issue(number: u64) -> Value {
    json!({
        "number": number,
        "body": "Affects: verification-harness",
    })
}

impl Sandbox {
    fn run(&self, args: &[&str]) -> Output {
        support::xtask(&self.dir)
            .args(args)
            .env("KURAMA_XTASK_ROOT", &self.repo)
            .env("KURAMA_FAKE_GH_ISSUES", &self.issues)
            .env("KURAMA_FAKE_GH_LOG", &self.log)
            .output()
            .unwrap()
    }

    /// The scratch repository has no feature map; judge against this one.
    fn copy_feature_map(&self) {
        let features = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.agent/features");
        let target = self.repo.join(".agent/features");
        std::fs::create_dir_all(&target).unwrap();
        for entry in std::fs::read_dir(features).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }

    fn worktree(&self, issue: u64) -> PathBuf {
        self.dir.join(format!("repo-{issue}"))
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// `conflicts` and `issue-check` read an issue body
/// through `gh issue view`, and what they judge is that body.
#[test]
fn github_a_posted_body_is_what_the_commands_judge() {
    let sandbox = sandbox(json!([
        issue(84),
        {
            "number": 85, "title": "t", "labels": [], "blockers": [], "status": "Backlog",
            "body": "Affects: nothing-like-a-feature\n"
        }
    ]));
    sandbox.copy_feature_map();

    let good = sandbox.run(&["issue-check", "84"]);
    let bad = sandbox.run(&["issue-check", "85"]);
    let missing = sandbox.run(&["conflicts", "84", "99"]);

    assert!(good.status.success(), "{}", stderr(&good));
    assert!(
        String::from_utf8_lossy(&good.stdout).contains("verification-harness"),
        "{}",
        String::from_utf8_lossy(&good.stdout)
    );
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stdout).contains("nothing-like-a-feature"),
        "{}",
        String::from_utf8_lossy(&bad.stdout)
    );
    assert!(!missing.status.success());
    assert!(
        stderr(&missing).contains("gh issue view 99 failed"),
        "{}",
        stderr(&missing)
    );
}

/// A body `gh issue view` answers with.
fn posted(number: u64, body: &str) -> Value {
    let mut state = issue(number);
    state["body"] = json!(body);
    state
}

/// The issue numbers `gh issue view` was asked for, in order.
fn viewed_issues(sandbox: &Sandbox) -> Vec<u64> {
    std::fs::read_to_string(&sandbox.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Vec<String>>(line).ok())
        .filter(|args| args[..2] == ["issue", "view"])
        .map(|args| args[2].parse().unwrap())
        .collect()
}

/// `conflicts` judges the `Affects:` lines of the bodies `gh` answers with:
/// two issues of one feature are serial, two of unrelated features parallel.
#[test]
fn github_conflicts_judges_the_posted_affects_lines() {
    let sandbox = sandbox(json!([
        posted(84, "Affects: oauth\n"),
        posted(85, "Affects: oauth\n"),
        posted(86, "Affects: local-analytics\n")
    ]));
    sandbox.copy_feature_map();

    let output = sandbox.run(&["conflicts", "84", "85", "86", "--json"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
    let verdicts: Vec<(u64, u64, &str)> = answer["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            (
                pair["a"].as_u64().unwrap(),
                pair["b"].as_u64().unwrap(),
                pair["verdict"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        verdicts,
        [
            (84, 85, "serial"),
            (84, 86, "parallel"),
            (85, 86, "parallel")
        ]
    );
    assert_eq!(viewed_issues(&sandbox), [84, 85, 86]);

    let text = sandbox.run(&["conflicts", "84", "85"]);
    assert!(text.status.success(), "{}", stderr(&text));
    assert!(
        String::from_utf8_lossy(&text.stdout).contains("#84 + #85  serial"),
        "{}",
        String::from_utf8_lossy(&text.stdout)
    );
}

/// Each worktree reads its own copy of the daily configuration, so a key one
/// branch adds cannot make another branch's binary refuse the file; removing
/// the worktree removes the copy and the `kurama-<ISSUE>` it installed.
#[test]
fn github_a_worktree_gets_its_own_configuration_and_remove_takes_its_binary() {
    let sandbox = sandbox(json!([issue(84), issue(85)]));
    let daily = sandbox.dir.join("home/.config/kurama/config.toml");
    std::fs::create_dir_all(daily.parent().unwrap()).unwrap();
    std::fs::write(&daily, "[aws]\nregion = \"ap-northeast-1\"\n").unwrap();
    let bin = sandbox.dir.join("cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("kurama"), "daily").unwrap();

    for number in ["84", "85"] {
        let output = sandbox.run(&["worktree", "add", number]);
        assert!(output.status.success(), "{}", stderr(&output));
        // git answers /private/var for the /var the temp directory names.
        let hint = stderr(&output);
        let line = hint
            .lines()
            .find(|line| line.contains("export KURAMA_CONFIG_PATH="))
            .unwrap_or_else(|| panic!("no export line: {hint}"));
        assert!(
            line.ends_with(&format!("/repo-{number}/.kurama/config.toml")),
            "{line}"
        );
    }
    let own = sandbox.worktree(84).join(".kurama/config.toml");
    let other = sandbox.worktree(85).join(".kurama/config.toml");
    assert_eq!(
        std::fs::read_to_string(&own).unwrap(),
        std::fs::read_to_string(&daily).unwrap()
    );
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&own).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // A section #84's branch adds reaches neither #85 nor the daily file.
    std::fs::write(&own, "[aws]\nregion = \"ap-northeast-1\"\n[new_section]\n").unwrap();
    assert!(
        !std::fs::read_to_string(&other)
            .unwrap()
            .contains("new_section")
    );
    assert!(
        !std::fs::read_to_string(&daily)
            .unwrap()
            .contains("new_section")
    );

    // What `add --install` would have left.
    std::fs::write(bin.join("kurama-84"), "branch build").unwrap();
    let output = sandbox.run(&["worktree", "remove", "84"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!own.exists());
    assert!(!bin.join("kurama-84").exists());
    assert_eq!(
        std::fs::read_to_string(bin.join("kurama")).unwrap(),
        "daily"
    );
    assert!(other.exists());
}

/// A commit no remote and no other branch has stops `remove`: the worktree,
/// its branch and its `target/` stay.
#[test]
fn github_worktree_remove_preserves_unpushed_work() {
    let sandbox = sandbox(json!([issue(84)]));
    let added = sandbox.run(&["worktree", "add", "84"]);
    assert!(added.status.success(), "{}", stderr(&added));
    let worktree = sandbox.worktree(84);
    std::fs::create_dir_all(worktree.join("target/debug")).unwrap();
    std::fs::write(worktree.join("target/debug/built"), "built").unwrap();
    std::fs::write(worktree.join("work.txt"), "unpushed\n").unwrap();
    git(&worktree, &["add", "work.txt"]);
    git(
        &worktree,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "unpushed work",
        ],
    );

    let output = sandbox.run(&["worktree", "remove", "84"]);

    assert!(
        !output.status.success(),
        "a worktree with unpushed work was removed"
    );
    assert!(
        stderr(&output).contains("still holds work: 1 commit(s)")
            && stderr(&output).contains("unpushed work"),
        "{}",
        stderr(&output)
    );
    assert!(worktree.join("work.txt").is_file());
    assert!(worktree.join("target/debug/built").is_file());
    assert!(git(&sandbox.repo, &["branch", "--list", "feat/84"]).contains("feat/84"));
}

/// A worktree starts from a clone of the main checkout's `target/`, so its
/// first build reuses what the main checkout compiled; without one it says so
/// and goes on as before. `cp -c`, which costs no disk, is of macOS alone.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "needs `cp -c`")]
fn github_worktree_add_clones_the_main_target_directory() {
    let sandbox = sandbox(json!([issue(84), issue(85), issue(86)]));

    let bare = sandbox.run(&["worktree", "add", "85"]);
    assert!(bare.status.success(), "{}", stderr(&bare));
    assert!(
        stderr(&bare).contains("has no target/ to clone"),
        "{}",
        stderr(&bare)
    );
    assert!(!sandbox.worktree(85).join("target").exists());

    let built = sandbox.repo.join("target/debug/build/libduckdb-sys-1/out");
    std::fs::create_dir_all(&built).unwrap();
    std::fs::write(built.join("libduckdb.a"), "compiled once").unwrap();
    // The reports are the main checkout's own: a mutation report there is not
    // a result of the worktree's branch.
    let reports = sandbox.repo.join("target/agent/xtask/mutants.out");
    std::fs::create_dir_all(&reports).unwrap();
    std::fs::write(reports.join("missed.txt"), "xtask/src/impact.rs:1:1: m\n").unwrap();

    let output = sandbox.run(&["worktree", "add", "84"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("target/ cloned from"),
        "{}",
        stderr(&output)
    );
    // A clone that fails is said and skipped; the worktree is still made.
    let unreadable = sandbox.repo.join("target/debug/unreadable");
    std::fs::write(&unreadable, "").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    let failed = sandbox.run(&["worktree", "add", "86"]);
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(failed.status.success(), "{}", stderr(&failed));
    assert!(
        stderr(&failed).contains("target/ was not cloned")
            && stderr(&failed).contains("Permission denied"),
        "{}",
        stderr(&failed)
    );

    let cloned = sandbox
        .worktree(84)
        .join("target/debug/build/libduckdb-sys-1/out/libduckdb.a");
    assert_eq!(std::fs::read_to_string(&cloned).unwrap(), "compiled once");
    assert!(!sandbox.worktree(84).join("target/agent").exists());
    assert!(reports.join("missed.txt").exists());
    // A copy, not a link: a build in the worktree leaves the main one alone.
    std::fs::write(&cloned, "rebuilt in the worktree").unwrap();
    assert_eq!(
        std::fs::read_to_string(built.join("libduckdb.a")).unwrap(),
        "compiled once"
    );
}

/// Work without an issue is named by its branch, and starts from `main` as
/// `origin` has it: the main checkout stays on `main` while every session works
/// in a worktree, so its own `main` is only as fresh as its last pull.
#[test]
fn github_a_worktree_for_a_branch_starts_from_the_fetched_main() {
    let sandbox = sandbox(json!([]));
    let other = add_origin(&sandbox);
    // Someone else's pull request merged after the main checkout's last pull.
    commit(&other, "merged elsewhere");
    git(&other, &["push", "-q", "origin", "main"]);

    let output = sandbox.run(&["worktree", "add", "ci/split-gate"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let worktree = sandbox.dir.join("repo-ci-split-gate");
    assert_eq!(
        git(&worktree, &["branch", "--show-current"]).trim(),
        "ci/split-gate"
    );
    assert_eq!(
        git(&worktree, &["log", "-1", "--format=%s"]).trim(),
        "merged elsewhere"
    );
    // The branch is pushed under its own name, never into `main`.
    let upstream = support::git(&worktree)
        .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
        .output()
        .unwrap();
    assert!(
        !upstream.status.success(),
        "{}",
        String::from_utf8_lossy(&upstream.stdout)
    );

    let removed = sandbox.run(&["worktree", "remove", "ci/split-gate"]);

    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(!worktree.exists());
}

/// A bare `origin` for the sandbox repository, and a second clone of it that
/// stands for everyone else.
fn add_origin(sandbox: &Sandbox) -> PathBuf {
    let origin = sandbox.dir.join("origin.git");
    git(
        &sandbox.dir,
        &["clone", "-q", "--bare", "repo", "origin.git"],
    );
    git(
        &sandbox.repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    git(
        &sandbox.dir,
        &["clone", "-q", &origin.to_string_lossy(), "other"],
    );
    sandbox.dir.join("other")
}

fn commit(repo: &Path, message: &str) {
    git(
        repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            message,
        ],
    );
}

/// Offline, a new worktree still starts from the `origin/main` the last fetch
/// brought, which is newer than a `main` nobody pulls.
#[test]
fn github_an_offline_worktree_starts_from_the_last_fetched_main() {
    let sandbox = sandbox(json!([]));
    let other = add_origin(&sandbox);
    commit(&other, "merged elsewhere");
    git(&other, &["push", "-q", "origin", "main"]);
    git(&sandbox.repo, &["fetch", "-q", "origin"]);
    let missing = sandbox.dir.join("missing.git");
    git(
        &sandbox.repo,
        &["remote", "set-url", "origin", &missing.to_string_lossy()],
    );

    let output = sandbox.run(&["worktree", "add", "ci/offline"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("was not fetched"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        git(
            &sandbox.dir.join("repo-ci-offline"),
            &["log", "-1", "--format=%s"]
        )
        .trim(),
        "merged elsewhere"
    );
}

/// After the merge, `remove` takes the branch too: `origin/main` holds its
/// commits, and `git branch -d` would compare it with a `main` nobody pulls.
/// A branch `origin/main` does not hold yet stays.
#[test]
fn github_remove_deletes_the_branch_once_origin_main_has_merged_it() {
    let sandbox = sandbox(json!([]));
    let other = add_origin(&sandbox);
    for branch in ["ci/merged", "ci/open"] {
        let added = sandbox.run(&["worktree", "add", branch]);
        assert!(added.status.success(), "{}", stderr(&added));
        let worktree = sandbox
            .dir
            .join(format!("repo-{}", branch.replace('/', "-")));
        commit(&worktree, &format!("work on {branch}"));
        git(&worktree, &["push", "-q", "origin", branch]);
    }
    // The pull request of ci/merged lands, as a merge commit.
    git(&other, &["fetch", "-q", "origin"]);
    git(
        &other,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "Merge ci/merged",
            "origin/ci/merged",
        ],
    );
    git(&other, &["push", "-q", "origin", "main"]);

    // Run from inside the worktree it removes, as an agent there would: the
    // branch is deleted from the main checkout, after the worktree is gone.
    let merged = support::xtask(&sandbox.dir)
        .args(["worktree", "remove", "ci/merged"])
        .env("KURAMA_XTASK_ROOT", sandbox.dir.join("repo-ci-merged"))
        .output()
        .unwrap();
    let open = sandbox.run(&["worktree", "remove", "ci/open"]);

    assert!(merged.status.success(), "{}", stderr(&merged));
    assert!(git(&sandbox.repo, &["branch", "--list", "ci/merged"]).is_empty());
    assert!(
        stderr(&merged).contains("deleted the branch ci/merged"),
        "{}",
        stderr(&merged)
    );
    assert!(open.status.success(), "{}", stderr(&open));
    assert!(git(&sandbox.repo, &["branch", "--list", "ci/open"]).contains("ci/open"));
    assert!(stderr(&open).contains("still here"), "{}", stderr(&open));
}
