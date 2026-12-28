//! `cargo xtask release <VERSION>`: the commit that cuts a release, on a
//! branch of its own (#80).
//!
//! Cutting 0.3.0 by hand took five steps and two went wrong: the version in
//! `Cargo.toml`, the `kurama` entries of the lockfile, a `## <version> -
//! <date>` heading under `Unreleased`, `site/commands.json` from the new
//! build, and the tag. This makes the first four on `chore/release-<VERSION>`,
//! changing only those lines, and prints the rest: push, open the pull
//! request, and tag `main` once it is merged, which starts `release.yml`.
//! It refuses when `Unreleased` is empty or real-environment evidence is
//! stale, before it changes anything.

use crate::{DuckDb, git, root, target_dir};

const USAGE: &str = "\
usage: cargo xtask release <VERSION>

On a clean main: refuse when CHANGELOG.md has nothing under Unreleased or
`cargo xtask verify-real --check` fails; otherwise, on a new branch
chore/release-<VERSION>, set the version in Cargo.toml, update the workspace
entries of Cargo.lock, add `## <VERSION> - <today>` under Unreleased, rewrite
site/commands.json from the new build, commit, and print the commands that
push it, open the pull request and tag main after the merge.
";

pub fn release(args: &[String]) -> Result<(), String> {
    let version = match args {
        [flag] if flag == "--help" || flag == "-h" => {
            print!("{USAGE}");
            return Ok(());
        }
        [version] => version.clone(),
        _ => return Err(USAGE.to_string()),
    };
    if git(&["rev-parse", "--abbrev-ref", "HEAD"])?.trim() != "main" {
        return Err("run it on main".into());
    }
    if !git(&["status", "--porcelain", "--untracked-files=no"])?
        .trim()
        .is_empty()
    {
        return Err("the working tree has changes; commit or stash them first".into());
    }
    let manifest_path = root().join("Cargo.toml");
    let manifest = read(&manifest_path)?;
    let bumped = set_package_version(&manifest, &version)?;
    let changelog_path = root().join("CHANGELOG.md");
    let date = crate::clock::local_date();
    let changelog = cut_changelog(&read(&changelog_path)?, &version, &date)?;
    crate::verify_real::verify_real(&["--check".to_string()])
        .map_err(|error| format!("real-environment evidence: {error}"))?;

    // The library the build below links, fetched before anything changes:
    // a failed download leaves no half-made branch.
    DuckDb::Prebuilt.cargo()?;
    let branch = format!("chore/release-{version}");
    git(&["switch", "-c", &branch])?;
    write(&manifest_path, &bumped)?;
    write(&changelog_path, &changelog)?;
    run_cargo(&["update", "--workspace", "--offline"])?;
    run_cargo(&["build", "--locked", "--bin", "kurama"])?;
    let commands = std::process::Command::new(target_dir().join("debug/kurama"))
        .args(["agent", "--json"])
        .output()
        .map_err(|error| format!("kurama agent --json: {error}"))?;
    if !commands.status.success() {
        return Err("kurama agent --json failed".into());
    }
    std::fs::write(root().join("site/commands.json"), &commands.stdout)
        .map_err(|error| format!("site/commands.json: {error}"))?;
    git(&[
        "add",
        "Cargo.toml",
        "Cargo.lock",
        "CHANGELOG.md",
        "site/commands.json",
    ])?;
    git(&["commit", "-q", "-m", &format!("chore: release {version}")])?;
    println!(
        "{branch}: version, Cargo.lock, CHANGELOG.md and site/commands.json for {version}.\n\
         Next:\n  \
         git push -u origin {branch}\n  \
         gh workflow run ci.yml --ref {branch}\n  \
         cargo xtask check   # the macOS half, on this Mac\n  \
         gh pr create --base main --title \"chore: release {version}\" --body \"Release {version}.\"\n\
         Once it is merged:\n  \
         git switch main && git pull && git tag v{version} && git push origin v{version}"
    );
    Ok(())
}

/// `Cargo.toml` with the `[package]` version set to `version`, which has to
/// be a later `MAJOR.MINOR.PATCH` than the one there.
fn set_package_version(manifest: &str, version: &str) -> Result<String, String> {
    let next = parse_version(version)?;
    let package = manifest
        .find("\n[package]\n")
        .ok_or("Cargo.toml has no [package] table")?;
    let line_start = manifest[package..]
        .find("\nversion = \"")
        .map(|at| package + at + 1)
        .ok_or("[package] has no version")?;
    let line_end = line_start + manifest[line_start..].find('\n').unwrap_or(0);
    let current = manifest[line_start..line_end]
        .trim_start_matches("version = \"")
        .trim_end_matches('"');
    if next <= parse_version(current)? {
        return Err(format!("{version} is not later than {current}"));
    }
    Ok(format!(
        "{}version = \"{version}\"{}",
        &manifest[..line_start],
        &manifest[line_end..]
    ))
}

fn parse_version(version: &str) -> Result<(u64, u64, u64), String> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| part.parse().map_err(|_| ()))
        .collect::<Result<_, _>>()
        .map_err(|()| format!("`{version}` is not MAJOR.MINOR.PATCH"))?;
    match parts.as_slice() {
        [major, minor, patch] => Ok((*major, *minor, *patch)),
        _ => Err(format!("`{version}` is not MAJOR.MINOR.PATCH")),
    }
}

/// `CHANGELOG.md` with `## <version> - <date>` right under `## Unreleased`,
/// so what was under `Unreleased` becomes that release's notes (dist reads
/// them from that section) and `Unreleased` starts empty again.
fn cut_changelog(changelog: &str, version: &str, date: &str) -> Result<String, String> {
    const HEADING: &str = "## Unreleased\n";
    let start = changelog
        .find(HEADING)
        .ok_or("CHANGELOG.md has no `## Unreleased` section")?
        + HEADING.len();
    let end = changelog[start..]
        .find("\n## ")
        .map_or(changelog.len(), |at| start + at + 1);
    if changelog[start..end].trim().is_empty() {
        return Err(
            "CHANGELOG.md has nothing under Unreleased: there is nothing to release".into(),
        );
    }
    Ok(format!(
        "{}\n## {version} - {date}\n{}",
        &changelog[..start],
        &changelog[start..]
    ))
}

fn read(path: &std::path::Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn write(path: &std::path::Path, content: &str) -> Result<(), String> {
    std::fs::write(path, content).map_err(|error| format!("{}: {error}", path.display()))
}

/// A default build: the pinned DuckDB library, fetched first if this
/// checkout's gates have not (the main checkout's `check` builds bundled).
fn run_cargo(args: &[&str]) -> Result<(), String> {
    let status = DuckDb::Prebuilt
        .cargo()?
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo {} failed", args.join(" ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[workspace]\nmembers = [\"xtask\"]\n\n[package]\nname = \"kurama\"\nversion = \"0.3.0\"\nedition = \"2024\"\n\n[dependencies]\nserde = { version = \"1\" }\n";

    #[test]
    fn release_sets_only_the_package_version() {
        let bumped = set_package_version(MANIFEST, "0.3.1").unwrap();
        assert_eq!(bumped, MANIFEST.replace("0.3.0", "0.3.1"));
        assert!(bumped.contains("serde = { version = \"1\" }"));
    }

    #[test]
    fn release_refuses_a_version_that_is_not_later() {
        for version in ["0.3.0", "0.2.9", "1.0", "v0.4.0"] {
            assert!(set_package_version(MANIFEST, version).is_err(), "{version}");
        }
        assert!(set_package_version(MANIFEST, "0.10.0").is_ok());
    }

    #[test]
    fn release_moves_unreleased_under_the_new_heading() {
        let changelog = "# Changelog\n\nIntro.\n\n## Unreleased\n\n### Added\n\n- a thing\n\n## 0.3.0 - 2026-12-02\n\n- old\n";
        let cut = cut_changelog(changelog, "0.4.0", "2026-12-04").unwrap();
        assert_eq!(
            cut,
            "# Changelog\n\nIntro.\n\n## Unreleased\n\n## 0.4.0 - 2026-12-04\n\n### Added\n\n- a thing\n\n## 0.3.0 - 2026-12-02\n\n- old\n"
        );
    }

    #[test]
    fn release_refuses_an_empty_unreleased() {
        let changelog = "# Changelog\n\n## Unreleased\n\n## 0.3.0 - 2026-12-02\n\n- old\n";
        let refused = cut_changelog(changelog, "0.4.0", "2026-12-04").unwrap_err();
        assert!(refused.contains("nothing under Unreleased"), "{refused}");
    }
}
