//! The xtask paths that read GitHub or make a worktree, run as the binary
//! against `tests/fakes/gh` and a scratch git repository: the commands that
//! judge an issue body (`issue-check`, `conflicts`, `scenarios-check`), and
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

/// `conflicts`, `scenarios-check` and `issue-check` read an issue body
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

/// `scenarios-check` judges the checklist of the body `gh` answers against
/// the scenarios the test binary lists, which a fake `cargo` stands in for.
#[test]
fn github_scenarios_check_judges_the_posted_checklist() {
    let sandbox = sandbox(json!([
        posted(
            84,
            "Affects: oauth\n\n## Scenarios\n\n- [ ] oauth_login_works\n"
        ),
        posted(
            85,
            "Affects: oauth\n\n## Scenarios\n\n- [ ] oauth_logout_works\n"
        )
    ]));
    sandbox.copy_feature_map();
    let bin = sandbox.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cargo = bin.join("cargo");
    std::fs::write(
        &cargo,
        "#!/bin/sh\nprintf 'oauth::oauth_login_works: test\\n'\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |issue: &str| {
        support::xtask(&sandbox.dir)
            .args(["scenarios-check", issue])
            .env("KURAMA_XTASK_ROOT", &sandbox.repo)
            .env("KURAMA_FAKE_GH_ISSUES", &sandbox.issues)
            .env("KURAMA_FAKE_GH_LOG", &sandbox.log)
            .env(
                "PATH",
                format!(
                    "{}:{}:{}",
                    bin.display(),
                    support::fakes().display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .output()
            .unwrap()
    };

    let present = run("84");
    let missing = run("85");

    assert!(present.status.success(), "{}", stderr(&present));
    assert!(
        String::from_utf8_lossy(&present.stdout).contains("#84  satisfied"),
        "{}",
        String::from_utf8_lossy(&present.stdout)
    );
    assert!(!missing.status.success());
    let text = String::from_utf8_lossy(&missing.stdout);
    assert!(text.contains("#85  incomplete"), "{text}");
    assert!(
        text.contains("missing (declared") && text.contains("oauth_logout_works"),
        "{text}"
    );
    assert!(
        stderr(&missing).contains("issue #85 declares 1 scenario(s) that do not exist"),
        "{}",
        stderr(&missing)
    );
    assert_eq!(viewed_issues(&sandbox), [84, 85]);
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
/// and goes on as before.
#[test]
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
