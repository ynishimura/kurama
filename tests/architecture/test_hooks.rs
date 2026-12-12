//! Whether a variable that points kurama at a fake is read only by a build
//! that has the fakes (ARCH-048).
//!
//! Runtime scenarios move the keychain, the token store and the AWS
//! endpoints with `KURAMA_TEST_*` and `KURAMA_*_ENDPOINT`. A shipped build
//! that read one would send a person's role credentials wherever their
//! environment said, so each read is compiled with `test-fakes` only.

use crate::support::*;

const GUARD: &str = "#[cfg(feature = \"test-fakes\")]";

/// Whether `line` reads a variable only a fake has a use for.
fn reads_a_test_hook(line: &str) -> bool {
    let Some(name) = line
        .split_once("var(\"KURAMA_")
        .or_else(|| line.split_once("var_os(\"KURAMA_"))
        .and_then(|(_, rest)| rest.split('"').next())
    else {
        return false;
    };
    name.starts_with("TEST_") || name.ends_with("_ENDPOINT")
}

/// The lines (from 1) of `source` that read a test hook in code a shipped
/// build compiles: the guard is neither on the line above the read nor on
/// the function the read opens.
///
/// It reads lines, not syntax: a guard further up than two lines (on a
/// module, or on a function that reads late) is not seen and is reported.
fn unguarded_test_hooks(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    (0..lines.len())
        .filter(|&at| !lines[at].trim_start().starts_with("//") && reads_a_test_hook(lines[at]))
        .filter(|&at| {
            !lines[at.saturating_sub(2)..at]
                .iter()
                .any(|line| line.trim() == GUARD)
        })
        .map(|at| at + 1)
        .collect()
}

#[test]
fn a_test_hook_variable_is_read_only_with_test_fakes() {
    let unguarded: Vec<String> = rust_files(&root().join("src"))
        .into_iter()
        .filter_map(|path| Some((production_code(&path)?, path)))
        .flat_map(|(code, path)| {
            let lines: Vec<&str> = code.lines().collect();
            unguarded_test_hooks(&code)
                .into_iter()
                .map(|number| location(&path, number - 1, lines[number - 1]))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        unguarded.is_empty(),
        "ARCH-048: a shipped build reads a variable that points it at a fake; \
         put {GUARD} on the line above:\n{}",
        unguarded.join("\n")
    );
}

#[test]
fn a_test_hook_read_without_the_guard_is_found() {
    for fixture in [
        "fn endpoint() -> String {\n    std::env::var(\"KURAMA_FEDERATION_ENDPOINT\").unwrap_or_default()\n}\n",
        "fn store() {\n    if let Some(path) = std::env::var_os(\"KURAMA_TEST_TOKEN_STORE_FILE\") {\n    }\n}\n",
        "#[cfg(feature = \"test-fakes\")]\nfn other() {}\n\nfn endpoint() {\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
    ] {
        assert_detected(
            "ARCH-048",
            !unguarded_test_hooks(fixture).is_empty(),
            fixture,
        );
    }
}

#[test]
fn a_guarded_read_a_comment_or_another_variable_is_not_found() {
    for fixture in [
        "fn endpoint() -> String {\n    #[cfg(feature = \"test-fakes\")]\n    if let Ok(endpoint) = std::env::var(\"KURAMA_FEDERATION_ENDPOINT\") {\n        return endpoint;\n    }\n    DEFAULT.to_string()\n}\n",
        "#[cfg(feature = \"test-fakes\")]\npub fn fake_denial() -> Option<Denied> {\n    let code = std::env::var(\"KURAMA_TEST_KEYCHAIN_DENIED\").ok()?;\n    None\n}\n",
        "// std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\") is read by the fakes\nfn nothing() {}\n",
        "fn config() {\n    let _ = std::env::var(\"KURAMA_CONFIG_PATH\");\n    let _ = std::env::var(\"KURAMA_LOG_FORMAT\");\n}\n",
    ] {
        assert_allowed(
            "ARCH-048",
            unguarded_test_hooks(fixture).is_empty(),
            fixture,
        );
    }
}
