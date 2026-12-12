//! Whether a variable that points kurama at a fake is read only by a build
//! that has the fakes (ARCH-048).
//!
//! Runtime scenarios move the keychain, the token store and the AWS
//! endpoints with `KURAMA_TEST_*` and `KURAMA_*_ENDPOINT`. A shipped build
//! that read one would send a person's role credentials wherever their
//! environment said, so each read is compiled with `test-fakes` only.

use crate::support::*;

const GUARD: &str = "#[cfg(feature = \"test-fakes\")]";

/// Whether `line` compiles what follows it only with `test-fakes`: the
/// guard itself, or a `cfg` that asks for the feature among other things.
fn is_guard(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("#[cfg(")
        && line.contains("feature = \"test-fakes\"")
        && !line.contains("not(")
}

/// Whether `line` names a variable only a fake has a use for. The name
/// alone counts, so a read through a constant is held to the rule where the
/// constant is declared.
fn names_a_test_hook(line: &str) -> bool {
    line.split("\"KURAMA_").skip(1).any(|rest| {
        let name = rest.split('"').next().unwrap_or_default();
        name.starts_with("TEST_") || name.ends_with("_ENDPOINT")
    })
}

fn opens_a_function(line: &str) -> bool {
    let line = line.trim_start();
    [
        "fn ",
        "pub fn ",
        "pub(crate) fn ",
        "pub(super) fn ",
        "async fn ",
        "pub async fn ",
    ]
    .iter()
    .any(|start| line.starts_with(start))
}

/// The lines (from 1) of `source` that name a test hook in code a shipped
/// build compiles. A line is guarded when the line above it is the guard,
/// or when the function it sits in carries the guard among its attributes.
///
/// It reads lines, not syntax: a name on a line of its own under a wrapped
/// call, or in a guarded module, is reported, and the fix is to keep the
/// read on one line under the guard.
fn unguarded_test_hooks(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    let is_code = |line: &str| !line.trim().is_empty() && !line.trim_start().starts_with("//");
    let guarded = |at: usize| {
        let above = |at: usize| (0..at).rev().find(|&before| is_code(lines[before]));
        if above(at).is_some_and(|before| is_guard(lines[before])) {
            return true;
        }
        let Some(function) = (0..at)
            .rev()
            .find(|&before| opens_a_function(lines[before]))
        else {
            return false;
        };
        (0..function)
            .rev()
            .take_while(|&before| lines[before].trim_start().starts_with("#["))
            .any(|before| is_guard(lines[before]))
    };
    (0..lines.len())
        .filter(|&at| is_code(lines[at]) && names_a_test_hook(lines[at]))
        .filter(|&at| !guarded(at))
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
        "ARCH-048: a shipped build names a variable that points it at a fake; \
         put {GUARD} on the line above, or on the function:\n{}",
        unguarded.join("\n")
    );
}

#[test]
fn a_test_hook_read_without_the_guard_is_found() {
    for fixture in [
        "fn endpoint() -> String {\n    std::env::var(\"KURAMA_FEDERATION_ENDPOINT\").unwrap_or_default()\n}\n",
        "fn store() {\n    if let Some(path) = std::env::var_os(\"KURAMA_TEST_TOKEN_STORE_FILE\") {\n    }\n}\n",
        // The guard of another function is not this one's.
        "#[cfg(feature = \"test-fakes\")]\nfn other() {}\n\nfn endpoint() {\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
        // Nor is the guard of the statement before.
        "fn endpoints() {\n    #[cfg(feature = \"test-fakes\")]\n    let a = std::env::var(\"KURAMA_TEST_A\");\n    let b = std::env::var(\"KURAMA_B_ENDPOINT\");\n}\n",
        // A name held in a constant is a read wherever the constant goes.
        "const ENDPOINT_VAR: &str = \"KURAMA_FEDERATION_ENDPOINT\";\n",
        // A build without the fakes is exactly the one that must not read.
        "fn endpoint() {\n    #[cfg(not(feature = \"test-fakes\"))]\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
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
        "#[cfg(feature = \"test-fakes\")]\npub fn fake_denial() -> Option<Denied> {\n    let first = 1;\n    let code = std::env::var(\"KURAMA_TEST_KEYCHAIN_DENIED\").ok()?;\n    None\n}\n",
        "#[cfg(all(feature = \"test-fakes\", target_os = \"macos\"))]\n#[allow(dead_code)]\nfn fake() {\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
        "fn endpoint() {\n    #[cfg(feature = \"test-fakes\")]\n    // The fake server of the runtime scenarios.\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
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
