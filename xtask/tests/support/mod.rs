//! The one way `xtask/tests/` starts the xtask binary: inside a scratch
//! directory, with everything that would reach the person's own environment
//! pointed into it.
//!
//! A test that inherits HOME copies the real kurama configuration, one that
//! inherits CARGO_HOME can install into the real `~/.cargo/bin`, and an
//! exported `KURAMA_CONFIG_PATH` or `KURAMA_XTASK_ROOT` would point xtask at
//! the person's files or repository. Every such variable is set or removed
//! here, so no test can forget one (`tests/architecture/` keeps the binary
//! from being started anywhere else).

use std::path::{Path, PathBuf};
use std::process::Command;

/// `tests/fakes/`, put first on PATH so `gh` is the fake.
#[allow(dead_code)]
pub fn fakes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fakes")
}

/// What a git hook exports to name the repository it runs for. A test run
/// from the pre-push hook inherits them, and a `git` started in a scratch
/// directory then acts on the real repository: `git init` there set
/// `core.bare = true` in its config (#73).
const GIT_REPOSITORY: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// `git` in `dir`, deaf to a repository an enclosing hook names.
// Not every test crate that includes this module runs git.
#[allow(dead_code)]
pub fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(dir);
    for name in GIT_REPOSITORY {
        command.env_remove(name);
    }
    command
}

/// A script at `path`, mode 755, for a test to run. A child `/bin/sh`
/// writes it: on Linux a file this process held open for writing can fail
/// to run with "Text file busy" while another test is forking.
// Not every test crate that includes this module writes one.
#[allow(dead_code)]
pub fn executable(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let written = Command::new("/bin/sh")
        .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
        .arg(path)
        .arg(body)
        .status()
        .unwrap();
    assert!(written.success(), "{}", path.display());
}

/// The xtask binary with `scratch/home` as HOME and `scratch/cargo` as
/// CARGO_HOME, no inherited kurama, xtask or git repository override, and the
/// fakes on PATH.
// Not every test crate that includes this module starts it.
#[allow(dead_code)]
pub fn xtask(scratch: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    for name in GIT_REPOSITORY {
        command.env_remove(name);
    }
    command
        .env("HOME", scratch.join("home"))
        .env("CARGO_HOME", scratch.join("cargo"))
        .env_remove("KURAMA_CONFIG_PATH")
        .env_remove("KURAMA_XTASK_ROOT")
        .env_remove("CARGO_TARGET_DIR")
        .env(
            "PATH",
            format!(
                "{}:{}",
                fakes().display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        );
    command
}
