//! `cargo xtask worktree add|list|remove <ISSUE|BRANCH>`: one worktree per
//! session.
//!
//! Agents work in worktrees and leave the main checkout on `main`: several of
//! them share this clone, and a branch switched in a checkout they share moves
//! every one of them. A checkout of this repository carries its own `target/`.
//! The three subcommands make the cost visible and reversible: `add` creates
//! the worktree and its branch from `main`, `list` prints what every worktree
//! spends on `target/` and what they spend together, and `remove` deletes both
//! -- unless the worktree still holds commits that no remote and no other
//! branch has, or changes that were never committed.
//!
//! An issue names its worktree and branch by its number (`feat/<ISSUE>-<slug>`);
//! work without an issue is named by its branch (`ci/split-branch-gate`).
//!
//! `add` also gives the worktree what trying it against real services needs
//! without touching what the other worktrees use: a copy of the daily
//! configuration at `.kurama/config.toml`, so a section one branch adds cannot
//! make another branch's binary refuse the file, and with `--install` a
//! signed `kurama-<NAME>`, which reads the same keychain entries because it
//! carries the same signature. `remove` deletes both.
//!
//! `add` starts the worktree's `target/` as an APFS clone (`cp -c -R`) of the
//! main checkout's, so what the main checkout built is not built again; the
//! blocks stay shared until a build rewrites them. `target/agent/` is dropped
//! from the clone: its reports are the main checkout's. It is a copy, not a
//! shared `CARGO_TARGET_DIR`, which runs another worktree's code.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::git;
use crate::issue::issue_number;

const USAGE: &str = "\
usage: cargo xtask worktree <add|list|remove> [ISSUE|BRANCH] [SLUG]

  add <ISSUE> [SLUG] [--install]
  add <BRANCH> [--install]
                      create ../<repo>-<NAME> on a new branch from main:
                      feat/<ISSUE>-<SLUG> for an issue, NAME its number; for
                      work without one, the BRANCH given (lowercase words such
                      as ci/split-branch-gate), NAME the branch with - for /.
                      target/ is cloned from the main checkout's (cp -c), less
                      target/agent/; the daily config is copied to
                      .kurama/config.toml in it; --install also installs its
                      signed build as ~/.cargo/bin/kurama-<NAME>
  list                every worktree of this clone with the size of its target/,
                      and what they add up to
  remove <ISSUE|BRANCH>
                      delete that worktree together with its target/ and its
                      kurama-<NAME>; refused while it holds uncommitted
                      changes, or commits that no remote and no other branch has
";

/// Feature work branches from `main` and merges back there (AGENTS.md).
const BASE_BRANCH: &str = "main";

/// What the listing calls a worktree that is on no branch.
const DETACHED: &str = "(detached)";

#[derive(Debug, PartialEq)]
enum Request {
    Help,
    Add {
        work: Work,
        slug: Option<String>,
        install: bool,
    },
    List,
    Remove {
        work: Work,
    },
}

/// What a worktree is for: an issue, or work without one, which its branch
/// names.
#[derive(Debug, PartialEq)]
enum Work {
    Issue(u64),
    Branch(String),
}

impl Work {
    /// `42`, `#42`, or a branch name: lowercase words, digits and hyphens,
    /// separated by single slashes.
    fn parse(arg: &str) -> Result<Self, String> {
        if let Ok(issue) = issue_number(arg, USAGE) {
            return Ok(Self::Issue(issue));
        }
        let words = arg.split('/').all(|word| {
            !word.is_empty()
                && !word.starts_with('-')
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
        if words {
            Ok(Self::Branch(arg.to_string()))
        } else {
            Err(format!(
                "`{arg}` is neither an issue number nor a branch name such as ci/split-branch-gate\n\n{USAGE}"
            ))
        }
    }

    /// What the worktree's directory and its installed binary are named after.
    fn name(&self) -> String {
        match self {
            Self::Issue(issue) => issue.to_string(),
            Self::Branch(branch) => branch.replace('/', "-"),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Worktree {
    path: PathBuf,
    branch: String,
}

pub fn worktree(args: &[String]) -> Result<(), String> {
    match parse(args)? {
        Request::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Request::Add {
            work,
            slug,
            install,
        } => add(&work, slug.as_deref(), install),
        Request::List => list(),
        Request::Remove { work } => remove(&work),
    }
}

fn parse(args: &[String]) -> Result<Request, String> {
    let install = args.iter().any(|arg| arg == "--install");
    let args: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--install")
        .collect();
    if install && args.first() != Some(&"add") {
        return Err(format!("--install belongs to `add`\n\n{USAGE}"));
    }
    match args.as_slice() {
        ["--help"] | ["-h"] | ["help"] => Ok(Request::Help),
        ["list"] => Ok(Request::List),
        ["add", rest @ ..] => parse_add(rest, install),
        ["remove", work] => Ok(Request::Remove {
            work: Work::parse(work)?,
        }),
        [] => Err(format!("a subcommand is needed\n\n{USAGE}")),
        _ => Err(format!(
            "`{}` is not a worktree subcommand\n\n{USAGE}",
            args.join(" ")
        )),
    }
}

/// The issue number, then at most one slug; or a branch name alone.
fn parse_add(rest: &[&str], install: bool) -> Result<Request, String> {
    let [work, slug @ ..] = rest else {
        return Err(format!(
            "`add` needs an issue number or a branch name\n\n{USAGE}"
        ));
    };
    let work = Work::parse(work)?;
    let slug = match slug {
        [] => None,
        [slug] if matches!(work, Work::Issue(_)) => Some((*slug).to_string()),
        [slug] => {
            return Err(format!(
                "`{slug}`: a branch name is the whole name, it takes no slug\n\n{USAGE}"
            ));
        }
        more => {
            return Err(format!(
                "`{}` is more than one slug\n\n{USAGE}",
                more.join(" ")
            ));
        }
    };
    Ok(Request::Add {
        work,
        slug,
        install,
    })
}

// ---------------------------------------------------------------------------
// add
// ---------------------------------------------------------------------------

fn add(work: &Work, slug: Option<&str>, install: bool) -> Result<(), String> {
    let main = main_worktree()?;
    let path = worktree_path(&main, work);
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    let branch = branch_name(work, slug);
    let base = fetch_base();
    // --no-track: from origin/main, git would make `main` the branch's
    // upstream, and a plain `git push` would then aim at it.
    git(&[
        "worktree",
        "add",
        "--no-track",
        "-b",
        &branch,
        &path.to_string_lossy(),
        &base,
    ])?;
    println!("{}\t{branch}", path.display());
    eprintln!("{}", clone_target(&main, &path));
    let config = match copy_daily_config(&path) {
        Ok(copied) => copied,
        Err(error) => {
            eprintln!("==> the configuration was not copied: {error}");
            None
        }
    };
    let installed = install && install_alias(&path, work);
    eprintln!(
        "==> cd {} && mise trust && cargo xtask branch-check",
        path.display()
    );
    eprint!(
        "{}",
        real_environment_hint(&path, work, config.is_some(), installed)
    );
    Ok(())
}

/// `main` as `origin` has it, fetched now: the main checkout stays on `main`
/// while every session works in a worktree, so its own `main` is as old as its
/// last pull. Offline it is the `origin/main` of the last fetch; a clone
/// without `origin` starts from its own `main`.
fn fetch_base() -> String {
    fetch_main();
    crate::default_base()
}

/// `git fetch origin main`, said and skipped when it fails: offline, the last
/// fetch is still the newest `main` there is.
fn fetch_main() {
    if let Err(error) = git(&["fetch", "--quiet", "origin", BASE_BRANCH]) {
        eprintln!("==> origin/{BASE_BRANCH} was not fetched: {error}");
    }
}

/// Starts the worktree's `target/` as a clone of the main checkout's
/// (`cp -c`: APFS clonefile, so only what a build rewrites takes new space),
/// less `target/agent/`, whose reports belong to the main checkout's runs.
/// Without one, or when the clone fails, the worktree builds from scratch as
/// it always did; the line returned says which.
fn clone_target(main: &Path, worktree: &Path) -> String {
    let source = main.join("target");
    if !source.is_dir() {
        return format!(
            "==> {} has no target/ to clone; the first build starts from scratch",
            main.display()
        );
    }
    let output = Command::new("cp")
        .args(["-c", "-R"])
        .arg(&source)
        .arg(worktree.join("target"))
        .output();
    match output {
        Ok(output) if output.status.success() => {
            // The reports under target/agent/ are the main checkout's runs,
            // not results of this branch. The clone was just made, so the
            // only error is its absence, which is what is wanted.
            let _ = std::fs::remove_dir_all(worktree.join("target/agent"));
            format!(
                "==> target/ cloned from {} without agent/ (shared blocks until a build rewrites them)",
                source.display()
            )
        }
        Ok(output) => format!(
            "==> target/ was not cloned ({}); the first build starts from scratch",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(error) => {
            format!("==> target/ was not cloned (cp: {error}); the first build starts from scratch")
        }
    }
}

/// The file kurama reads when nothing names another one. The same precedence
/// as `Config::config_source`: `KURAMA_CONFIG_PATH`, else
/// `~/.config/kurama/config.toml`.
fn daily_config() -> Option<PathBuf> {
    match std::env::var("KURAMA_CONFIG_PATH") {
        Ok(named) if !named.is_empty() => Some(PathBuf::from(named)),
        _ => std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".config/kurama/config.toml")),
    }
}

/// The configuration a real run in the checkout at `root` builds on: the
/// file `KURAMA_CONFIG_PATH` names, else the copy `add` made when `root` is a
/// worktree, else the daily file. The main checkout keeps no copy, so it
/// reads what the daily binary reads instead of a copy that goes stale.
pub(crate) fn checkout_config(root: &Path) -> Option<PathBuf> {
    config_for(
        root,
        std::env::var_os("KURAMA_CONFIG_PATH"),
        std::env::var_os("HOME"),
    )
}

fn config_for(
    root: &Path,
    named: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    if let Some(named) = named.filter(|named| !named.is_empty()) {
        return Some(named.into());
    }
    let copy = worktree_config(root);
    if copy.is_file() {
        return Some(copy);
    }
    home.map(|home| PathBuf::from(home).join(".config/kurama/config.toml"))
}

/// Where a worktree keeps its own configuration. `.kurama/` is ignored by git,
/// so the copy is never committed and does not stop `remove`.
fn worktree_config(worktree: &Path) -> PathBuf {
    worktree.join(".kurama/config.toml")
}

/// Copies the daily configuration into the worktree, readable by the owner
/// only. `None` when there is no daily configuration to copy.
fn copy_daily_config(worktree: &Path) -> Result<Option<PathBuf>, String> {
    let Some(source) = daily_config().filter(|source| source.is_file()) else {
        return Ok(None);
    };
    let target = worktree_config(worktree);
    std::fs::create_dir_all(target.parent().unwrap())
        .map_err(|error| format!("{}: {error}", target.display()))?;
    std::fs::copy(&source, &target).map_err(|error| format!("{}: {error}", target.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("{}: {error}", target.display()))?;
    Ok(Some(target))
}

/// The name the worktree's build is installed under.
fn alias(work: &Work) -> String {
    format!("kurama-{}", work.name())
}

/// `cargo xtask install-signed --as kurama-<NAME>`, run in the worktree so it
/// builds the worktree's code. A failure is reported, not fatal: the worktree
/// is already there and is what the work needs.
fn install_alias(worktree: &Path, work: &Work) -> bool {
    let arguments = install_arguments(work);
    eprintln!("==> cargo {}", arguments.join(" "));
    let installed = crate::cargo()
        .args(&arguments)
        .current_dir(worktree)
        .env_remove("KURAMA_XTASK_ROOT")
        .status()
        .is_ok_and(|status| status.success());
    if !installed {
        eprintln!(
            "==> {} was not installed; run `cargo {}` in the worktree",
            alias(work),
            arguments.join(" ")
        );
    }
    installed
}

fn install_arguments(work: &Work) -> Vec<String> {
    ["xtask", "install-signed", "--as", &alias(work)]
        .iter()
        .map(|arg| arg.to_string())
        .collect()
}

/// The one place that says how to start checking the worktree for real.
fn real_environment_hint(worktree: &Path, work: &Work, config: bool, installed: bool) -> String {
    let mut out = String::from("==> to try this worktree against real services:\n");
    if config {
        out.push_str(&format!(
            "    export KURAMA_CONFIG_PATH={}\n",
            worktree_config(worktree).display()
        ));
    } else {
        out.push_str("    (no daily configuration was found to copy)\n");
    }
    if installed {
        out.push_str(&format!("    {} status\n", alias(work)));
    } else {
        out.push_str(&format!(
            "    cargo xtask install-signed --as {}   # then {} status\n",
            alias(work),
            alias(work)
        ));
    }
    out
}

/// The branch of an issue: its number, and the words of the slug that says
/// what the work is. Without a slug the number alone names the branch. Work
/// without an issue was given its branch.
fn branch_name(work: &Work, slug: Option<&str>) -> String {
    let issue = match work {
        Work::Issue(issue) => issue,
        Work::Branch(branch) => return branch.clone(),
    };
    let mut words = String::new();
    for character in slug.unwrap_or_default().chars() {
        if character.is_ascii_alphanumeric() {
            words.push(character.to_ascii_lowercase());
        } else if !words.ends_with('-') {
            words.push('-');
        }
    }
    match words.trim_matches('-') {
        "" => format!("feat/{issue}"),
        words => format!("feat/{issue}-{words}"),
    }
}

/// Worktrees live next to the checkout they came from, named after it: the
/// main worktree of this clone plus the issue number or the branch.
fn worktree_path(main: &Path, work: &Work) -> PathBuf {
    let name = main.file_name().unwrap_or_default().to_string_lossy();
    main.with_file_name(format!("{name}-{}", work.name()))
}

/// The checkout the clone was made in: the parent of the common git directory,
/// which every linked worktree points at.
fn main_worktree() -> Result<PathBuf, String> {
    let common = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Path::new(common.trim())
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} has no parent directory", common.trim()))
}

// ---------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------

fn list() -> Result<(), String> {
    let worktrees = parse_worktrees(&git(&["worktree", "list", "--porcelain"])?);
    let sizes: Vec<u64> = worktrees
        .iter()
        .map(|worktree| directory_size(&worktree.path.join("target")))
        .collect();
    print!("{}", render_list(&worktrees, &sizes));
    Ok(())
}

/// `git worktree list --porcelain`: one paragraph per worktree, `worktree
/// <path>` first and `branch refs/heads/<name>` (or `detached`) among the rest.
fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut worktrees: Vec<Worktree> = Vec::new();
    for line in porcelain.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push(Worktree {
                path: PathBuf::from(path),
                branch: DETACHED.to_string(),
            });
        } else if let Some(reference) = line.strip_prefix("branch ")
            && let Some(last) = worktrees.last_mut()
        {
            last.branch = reference
                .strip_prefix("refs/heads/")
                .unwrap_or(reference)
                .to_string();
        }
    }
    worktrees
}

fn render_list(worktrees: &[Worktree], sizes: &[u64]) -> String {
    let paths: Vec<String> = worktrees
        .iter()
        .map(|worktree| worktree.path.display().to_string())
        .collect();
    let path_width = paths.iter().map(String::len).chain([5]).max().unwrap_or(5);
    let branch_width = worktrees
        .iter()
        .map(|worktree| worktree.branch.len())
        .chain([6])
        .max()
        .unwrap_or(6);
    let mut out = String::new();
    for ((path, worktree), size) in paths.iter().zip(worktrees).zip(sizes) {
        out.push_str(&format!(
            "{path:path_width$}  {:branch_width$}  {}\n",
            worktree.branch,
            human_size(*size)
        ));
    }
    out.push_str(&format!(
        "{:path_width$}  {:branch_width$}  {}\n",
        "total",
        "",
        human_size(sizes.iter().sum())
    ));
    out.push_str(
        "(a target/ that `worktree add` cloned shares its unchanged blocks with the main \
         checkout's; du counts them in each, so the total overstates the disk in use)\n",
    );
    out
}

/// `du -sk`, because walking a `target/` of a few hundred thousand files to
/// add up its blocks is the slow way to ask the file system what it knows.
pub(crate) fn directory_size(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    Command::new("du")
        .args(["-sk", &path.to_string_lossy()])
        .output()
        .map(|output| kilobytes(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or(0)
}

fn kilobytes(du_output: &str) -> u64 {
    du_output
        .split_whitespace()
        .next()
        .and_then(|blocks| blocks.parse().ok())
        .unwrap_or(0)
}

pub(crate) fn human_size(kilobytes: u64) -> String {
    const MEGABYTE: u64 = 1024;
    const GIGABYTE: u64 = 1024 * 1024;
    if kilobytes >= GIGABYTE {
        format!("{:.1} GB", kilobytes as f64 / GIGABYTE as f64)
    } else if kilobytes >= MEGABYTE {
        format!("{:.1} MB", kilobytes as f64 / MEGABYTE as f64)
    } else {
        format!("{kilobytes} KB")
    }
}

// ---------------------------------------------------------------------------
// remove
// ---------------------------------------------------------------------------

fn remove(work: &Work) -> Result<(), String> {
    let main = main_worktree()?;
    let path = worktree_path(&main, work);
    let worktrees = parse_worktrees(&git(&["worktree", "list", "--porcelain"])?);
    let Some(entry) = worktrees.iter().find(|worktree| worktree.path == path) else {
        return Err(format!(
            "no worktree at {}; run `cargo xtask worktree list`",
            path.display()
        ));
    };
    let query = unpushed_query(&entry.branch);
    let query: Vec<&str> = query.iter().map(String::as_str).collect();
    let blockers = removal_blockers(
        &git_in(&path, &query)?,
        &git_in(&path, &["status", "--porcelain"])?,
    );
    if !blockers.is_empty() {
        return Err(format!(
            "{} still holds work: {}",
            path.display(),
            blockers.join("; ")
        ));
    }

    let target = path.join("target");
    let freed = directory_size(&target);
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .map_err(|error| format!("{}: {error}", target.display()))?;
    }
    let branch = entry.branch.clone();
    git_in(
        &main,
        &["worktree", "remove", "--force", &path.to_string_lossy()],
    )?;
    remove_alias(work);
    println!("removed {} ({} freed)", path.display(), human_size(freed));
    if branch != DETACHED {
        eprintln!("{}", delete_merged_branch(&main, &branch));
    }
    Ok(())
}

/// The branch goes with its worktree once `origin/main` holds it: `main`
/// takes merge commits only, so a merged branch's tip is an ancestor there.
/// `git branch -d` would compare it with the main checkout's `main`, which
/// nobody pulls. A branch not merged yet stays, and nothing is lost. Git runs
/// in the main checkout: `remove` is often run from the worktree it removed.
fn delete_merged_branch(main_checkout: &Path, branch: &str) -> String {
    if let Err(error) = git_in(main_checkout, &["fetch", "--quiet", "origin", BASE_BRANCH]) {
        eprintln!("==> origin/{BASE_BRANCH} was not fetched: {error}");
    }
    let main = format!("origin/{BASE_BRANCH}");
    let reference = format!("refs/heads/{branch}");
    if git_in(
        main_checkout,
        &["merge-base", "--is-ancestor", &reference, &main],
    )
    .is_err()
    {
        return format!("==> the branch is still here, not in {main}: {branch}");
    }
    match git_in(main_checkout, &["branch", "-D", branch]) {
        Ok(_) => format!("==> deleted the branch {branch}: {main} has it"),
        Err(error) => format!("==> the branch {branch} is in {main} but was not deleted: {error}"),
    }
}

/// The commits this worktree's branch holds alone: on no remote, and on no
/// other branch either. A worktree's branch carries the commits of the `main`
/// it grew from; counting them would make every worktree unremovable while
/// saying nothing about this one's work.
///
/// The exclusion is relative to `refs/heads/`, and it is `--branches` rather
/// than `--all` because `--all` adds `HEAD` back whatever is excluded -- which
/// subtracts the branch from itself and reports every worktree as clean.
fn unpushed_query(branch: &str) -> Vec<String> {
    let mut args: Vec<String> = ["log", "--oneline", "HEAD", "--not"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    if branch != DETACHED {
        args.push(format!("--exclude={branch}"));
    }
    args.push("--branches".to_string());
    args.push("--remotes".to_string());
    args
}

/// Deletes `kurama-<ISSUE>` when `add --install` put one there.
fn remove_alias(work: &Work) {
    let Ok(installed) = crate::install_signed::installed_path(&alias(work)) else {
        return;
    };
    if installed.exists() {
        match std::fs::remove_file(&installed) {
            Ok(()) => eprintln!("==> removed {}", installed.display()),
            Err(error) => eprintln!("==> {} is still there: {error}", installed.display()),
        }
    }
}

/// What a removal would leave nowhere else. A worktree is deleted with its
/// `target/` and everything else inside it.
fn removal_blockers(unpushed: &str, status: &str) -> Vec<String> {
    let mut blockers = Vec::new();
    let commits: Vec<&str> = unpushed.lines().filter(|line| !line.is_empty()).collect();
    if !commits.is_empty() {
        blockers.push(format!(
            "{} commit(s) no remote and no other branch has ({})",
            commits.len(),
            commits.join(", ")
        ));
    }
    let changes = status.lines().filter(|line| !line.is_empty()).count();
    if changes > 0 {
        blockers.push(format!("{changes} uncommitted change(s)"));
    }
    blockers
}

fn git_in(directory: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(directory)
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "git {} in {} failed: {}",
            args.join(" "),
            directory.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    #[test]
    fn worktree_takes_one_subcommand_and_an_issue_number_or_a_branch() {
        assert_eq!(parse(&args(&["list"])).unwrap(), Request::List);
        assert_eq!(
            parse(&args(&["add", "48"])).unwrap(),
            Request::Add {
                work: Work::Issue(48),
                slug: None,
                install: false,
            }
        );
        assert_eq!(
            parse(&args(&["add", "#48", "two-stage-gate"])).unwrap(),
            Request::Add {
                work: Work::Issue(48),
                slug: Some("two-stage-gate".into()),
                install: false,
            }
        );
        assert_eq!(
            parse(&args(&["add", "48", "--install"])).unwrap(),
            Request::Add {
                work: Work::Issue(48),
                slug: None,
                install: true,
            }
        );
        assert!(parse(&args(&["add", "169", "#170", "xtask-tests"])).is_err());
        assert!(parse(&args(&["add", "48", "a", "b"])).is_err());
        // Work without an issue is named by its branch, which needs no slug.
        assert_eq!(
            parse(&args(&["add", "ci/split-branch-gate"])).unwrap(),
            Request::Add {
                work: Work::Branch("ci/split-branch-gate".into()),
                slug: None,
                install: false,
            }
        );
        assert!(parse(&args(&["add", "ci/split-branch-gate", "more"])).is_err());
        assert!(parse(&args(&["add", "CI/Gate"])).is_err());
        assert!(parse(&args(&["add", "ci//gate"])).is_err());
        assert!(parse(&args(&["add", "-gate"])).is_err());
        assert_eq!(
            parse(&args(&["remove", "ci/split-branch-gate"])).unwrap(),
            Request::Remove {
                work: Work::Branch("ci/split-branch-gate".into())
            }
        );
        assert!(parse(&args(&["remove", "48", "--install"])).is_err());
        assert_eq!(
            parse(&args(&["remove", "48"])).unwrap(),
            Request::Remove {
                work: Work::Issue(48)
            }
        );
        assert_eq!(parse(&args(&["--help"])).unwrap(), Request::Help);
        assert!(parse(&[]).is_err());
        assert!(parse(&args(&["add"])).is_err());
        assert!(parse(&args(&["remove", "HEAD"])).is_err());
        assert!(parse(&args(&["prune"])).is_err());
    }

    #[test]
    fn a_branch_is_named_after_the_issue_and_its_slug() {
        let issue = Work::Issue(53);
        assert_eq!(
            branch_name(&issue, Some("two-stage-gate")),
            "feat/53-two-stage-gate"
        );
        assert_eq!(
            branch_name(&issue, Some("Two Stage Gate")),
            "feat/53-two-stage-gate"
        );
        assert_eq!(branch_name(&issue, None), "feat/53");
        // A title in another script leaves no word a branch name can carry.
        assert_eq!(branch_name(&issue, Some("ゲート")), "feat/53");
        assert_eq!(
            branch_name(&Work::Branch("ci/split-branch-gate".into()), None),
            "ci/split-branch-gate"
        );
    }

    /// The path is derived from the main worktree, not from the current one:
    /// `add` run inside `kurama-53` must not create `kurama-53-54`.
    #[test]
    fn a_worktree_is_named_after_the_clone_and_the_work() {
        assert_eq!(
            worktree_path(Path::new("/w/kurama"), &Work::Issue(48)),
            PathBuf::from("/w/kurama-48")
        );
        // A branch's slash would put the worktree in a directory of its own.
        assert_eq!(
            worktree_path(
                Path::new("/w/kurama"),
                &Work::Branch("ci/split-branch-gate".into())
            ),
            PathBuf::from("/w/kurama-ci-split-branch-gate")
        );
    }

    #[test]
    fn worktrees_are_read_from_the_porcelain_listing() {
        let porcelain = "worktree /w/kurama\nHEAD abc\nbranch refs/heads/dev\n\n\
                         worktree /w/kurama-53\nHEAD def\nbranch refs/heads/feat/53-two-stage-gate\n\n\
                         worktree /w/kurama-9\nHEAD 012\ndetached\n";

        let worktrees = parse_worktrees(porcelain);

        assert_eq!(
            worktrees,
            [
                Worktree {
                    path: "/w/kurama".into(),
                    branch: "dev".into()
                },
                Worktree {
                    path: "/w/kurama-53".into(),
                    branch: "feat/53-two-stage-gate".into()
                },
                Worktree {
                    path: "/w/kurama-9".into(),
                    branch: "(detached)".into()
                },
            ]
        );
    }

    /// What parallel work costs is the sum, which no single `target/` shows.
    #[test]
    fn the_listing_ends_with_what_every_target_adds_up_to() {
        let worktrees = vec![
            Worktree {
                path: "/w/kurama".into(),
                branch: "dev".into(),
            },
            Worktree {
                path: "/w/kurama-53".into(),
                branch: "feat/53-two-stage-gate".into(),
            },
        ];

        let listing = render_list(&worktrees, &[6 * 1024 * 1024, 2 * 1024 * 1024]);

        assert!(listing.contains("/w/kurama-53"), "{listing}");
        assert!(listing.contains("feat/53-two-stage-gate"), "{listing}");
        assert!(listing.contains("6.0 GB"), "{listing}");
        assert!(listing.contains("8.0 GB\n"), "{listing}");
        // A cloned target/ is counted in each worktree du reads it from.
        assert!(listing.contains("du counts them in each"), "{listing}");
    }

    #[test]
    fn sizes_are_read_from_du_and_printed_in_the_unit_they_reach() {
        assert_eq!(kilobytes("2868432\t/w/kurama/target\n"), 2_868_432);
        assert_eq!(kilobytes(""), 0);
        assert_eq!(human_size(2_868_432), "2.7 GB");
        assert_eq!(human_size(5 * 1024), "5.0 MB");
        assert_eq!(human_size(0), "0 KB");
    }

    /// A worktree is deleted with its `target/` and everything else in it, so
    /// a commit that is nowhere else is what stops a removal.
    #[test]
    fn a_worktree_with_unpushed_commits_is_not_removed() {
        let blockers = removal_blockers("9fceb02 add the two-stage gate\n", "");

        assert_eq!(
            blockers,
            ["1 commit(s) no remote and no other branch has (9fceb02 add the two-stage gate)"]
        );
    }

    /// `main` is regularly ahead of `origin/main`, and every worktree branched
    /// from it carries those commits. Counting them would refuse every removal
    /// while saying nothing about the work done in this worktree.
    #[test]
    fn commits_the_branch_inherited_are_not_counted_as_its_own() {
        assert_eq!(
            unpushed_query("feat/53-two-stage-gate"),
            [
                "log",
                "--oneline",
                "HEAD",
                "--not",
                "--exclude=feat/53-two-stage-gate",
                "--branches",
                "--remotes",
            ]
        );
        // Nothing to exclude, and nothing to lose: a detached HEAD another ref
        // holds is reported by the same query.
        assert_eq!(
            unpushed_query(DETACHED),
            [
                "log",
                "--oneline",
                "HEAD",
                "--not",
                "--branches",
                "--remotes"
            ]
        );
    }

    #[test]
    fn uncommitted_changes_stop_a_removal_too() {
        let blockers = removal_blockers("", " M xtask/src/main.rs\n?? xtask/src/worktree.rs\n");

        assert_eq!(blockers, ["2 uncommitted change(s)"]);
    }

    #[test]
    fn a_pushed_and_clean_worktree_is_removed() {
        assert!(removal_blockers("", "").is_empty());
    }

    /// The installed name is the issue's, and the command is the one that
    /// keeps the signature.
    #[test]
    fn install_puts_the_worktree_build_under_the_worktree_name() {
        assert_eq!(
            install_arguments(&Work::Issue(86)),
            ["xtask", "install-signed", "--as", "kurama-86"]
        );
        assert_eq!(
            install_arguments(&Work::Branch("ci/split-branch-gate".into())),
            [
                "xtask",
                "install-signed",
                "--as",
                "kurama-ci-split-branch-gate"
            ]
        );
    }

    #[test]
    fn the_hint_names_the_config_and_the_binary_to_use() {
        let hint = real_environment_hint(Path::new("/w/kurama-86"), &Work::Issue(86), true, true);
        assert!(
            hint.contains("export KURAMA_CONFIG_PATH=/w/kurama-86/.kurama/config.toml"),
            "{hint}"
        );
        assert!(hint.contains("kurama-86 status"), "{hint}");

        let bare = real_environment_hint(Path::new("/w/kurama-86"), &Work::Issue(86), false, false);
        assert!(bare.contains("no daily configuration"), "{bare}");
        assert!(bare.contains("install-signed --as kurama-86"), "{bare}");
    }

    #[test]
    fn a_real_run_reads_the_named_file_then_a_worktree_copy_then_the_daily_file() {
        let root = std::env::temp_dir().join(format!("kurama-checkout-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let home = Some("/home/me".into());
        let daily = PathBuf::from("/home/me/.config/kurama/config.toml");

        assert_eq!(config_for(&root, None, home.clone()), Some(daily.clone()));
        assert_eq!(
            config_for(&root, Some("".into()), home.clone()),
            Some(daily)
        );
        std::fs::create_dir_all(root.join(".kurama")).unwrap();
        std::fs::write(worktree_config(&root), "").unwrap();
        assert_eq!(
            config_for(&root, None, home.clone()),
            Some(worktree_config(&root))
        );
        assert_eq!(
            config_for(&root, Some("/named.toml".into()), home),
            Some("/named.toml".into())
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
