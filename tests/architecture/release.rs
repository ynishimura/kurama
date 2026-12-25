//! What ships compiles DuckDB in, and a development build links the version
//! that ships (ARCH-049). A release has its binaries (ARCH-050).

use crate::support::*;

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The default build links the library scripts/dev-analytics.sh downloads
/// (`.cargo/config.toml`), so each build that ships names the bundled one:
/// dist's archives, and the license notices they carry, whose crates differ
/// (the bundled build has build dependencies of its own). A release that
/// forgot would ship a binary looking for libduckdb in the runner's target/.
#[test]
fn every_build_that_ships_compiles_duckdb_in() {
    let mut problems = Vec::new();
    let dist: toml::Table = read("dist-workspace.toml").parse().unwrap();
    let features = dist["dist"].get("features").and_then(|v| v.as_array());
    if features.is_none_or(|f| !f.iter().any(|v| v.as_str() == Some("bundled-duckdb"))) {
        problems
            .push("dist-workspace.toml: [dist] needs features = [\"bundled-duckdb\"]".to_string());
    }
    // release-build-setup.yml is what `dist generate` copies into
    // release.yml; release.yml is what runs.
    for path in [
        ".github/release-build-setup.yml",
        ".github/workflows/release.yml",
    ] {
        let source = read(path);
        let about: Vec<&str> = source
            .lines()
            .filter(|line| line.contains("cargo about generate"))
            .collect();
        if about.is_empty()
            || about
                .iter()
                .any(|line| !line.contains("--features bundled-duckdb"))
        {
            problems.push(format!(
                "{path}: `cargo about generate` needs --features bundled-duckdb"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// GitHub drops the output of a job that has `Bearer` and a word in it, as if
/// it were a secret. The plan had the release notes with it, so the matrix was
/// gone, the builds were skipped, and 0.5.0 was published without a binary.
/// `dist generate` writes both lines as they were.
#[test]
fn a_release_is_published_with_its_binaries_only() {
    let source = read(".github/workflows/release.yml");
    let mut problems = Vec::new();
    let plan = r#"jq -c "del(.announcement_changelog, .announcement_github_body)" plan-dist-manifest.json"#;
    if !source.contains(plan) {
        problems.push(format!("the output of `plan` is not `{plan}`"));
    }
    let publishing = "needs.plan.outputs.publishing == 'true' && needs.build-global-artifacts.result == 'success' && needs.build-local-artifacts.result == 'success' }}";
    if !source.contains(publishing) {
        problems.push(format!(
            "the `if` of `host` does not end with `{publishing}`"
        ));
    }
    assert!(problems.is_empty(), "release.yml: {}", problems.join("\n"));
}

/// `libduckdb-sys` 1.MMmmpp.x carries DuckDB MM.mm.pp. The script downloads
/// that release and `.cargo/config.toml` names its directory: after an
/// upgrade the old library is not at the new path, so a build stops and
/// says to run the script instead of linking the old one.
#[test]
fn the_development_library_is_the_duckdb_version_that_ships() {
    let manifest: toml::Table = read("Cargo.toml").parse().unwrap();
    let requirement = manifest["dependencies"]["libduckdb-sys"]["version"]
        .as_str()
        .unwrap();
    let encoded: u32 = requirement
        .trim_start_matches('=')
        .split('.')
        .nth(1)
        .and_then(|part| part.parse().ok())
        .unwrap_or_else(|| panic!("libduckdb-sys {requirement}: expected =1.MMmmpp.x"));
    let shipped = format!(
        "{}.{}.{}",
        encoded / 10000,
        encoded / 100 % 100,
        encoded % 100
    );

    let mut problems = Vec::new();
    let script = read("scripts/dev-analytics.sh");
    if !script
        .lines()
        .any(|line| line == format!("version={shipped}"))
    {
        problems.push(format!("scripts/dev-analytics.sh: version={shipped}"));
    }
    let config: toml::Table = read(".cargo/config.toml").parse().unwrap();
    for name in ["DUCKDB_LIB_DIR", "DUCKDB_INCLUDE_DIR"] {
        let value = config["env"][name]["value"].as_str().unwrap();
        if value != format!("target/dev-duckdb/{shipped}/current") {
            problems.push(format!(
                ".cargo/config.toml: {name} = target/dev-duckdb/{shipped}/current, not {value}"
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
