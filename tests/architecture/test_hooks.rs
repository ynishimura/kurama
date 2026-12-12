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
/// guard itself, or a `cfg(all(..))` that asks for the feature among other
/// things. An `any(..)` or a `not(..)` anywhere in it is not trusted to.
fn is_guard(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("#[cfg(")
        && line.contains("feature = \"test-fakes\"")
        && !line.contains("not(")
        && !line.contains("any(")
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

/// Whether `line` opens a function, whatever its visibility and qualifiers.
fn opens_a_function(line: &str) -> bool {
    let Some((qualifiers, _)) = line.trim_start().split_once("fn ") else {
        return false;
    };
    qualifiers.split_whitespace().all(|word| {
        word.starts_with("pub")
            || word.ends_with(')')
            || word.starts_with('"')
            || ["const", "async", "unsafe", "extern"].contains(&word)
    })
}

/// The lines (from 1) of `source` that name a test hook in code a shipped
/// build compiles. A line is guarded when the line above it is the guard,
/// or when a function it sits inside carries the guard among its
/// attributes.
///
/// It reads lines, not syntax: braces are counted as written (one in a
/// string or a comment counts), a name on a line of its own under a wrapped
/// call or in a guarded module is reported, and a name put together by a
/// macro is not seen. The fix for a report is to keep the read on one line
/// under the guard.
fn unguarded_test_hooks(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    let is_code = |line: &str| !line.trim().is_empty() && !line.trim_start().starts_with("//");
    // Whether the body the function at `function` opens is still open at `at`.
    let encloses = |function: usize, at: usize| {
        let mut depth = 0i64;
        let mut opened = false;
        for line in &lines[function..at] {
            depth += line.matches('{').count() as i64;
            opened |= depth > 0;
            depth -= line.matches('}').count() as i64;
            if opened && depth <= 0 {
                return false;
            }
        }
        opened
    };
    let carries_the_guard = |function: usize| {
        (0..function)
            .rev()
            .take_while(|&before| lines[before].trim_start().starts_with("#["))
            .any(|before| is_guard(lines[before]))
    };
    let guarded = |at: usize| {
        let above = (0..at).rev().find(|&before| is_code(lines[before]));
        above.is_some_and(|before| is_guard(lines[before]))
            || (0..at)
                .filter(|&before| opens_a_function(lines[before]) && encloses(before, at))
                .any(carries_the_guard)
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
        // A guarded function that has ended guards nothing after it: not a
        // constant, not the next function whatever its qualifiers, not the
        // function it was nested in.
        "#[cfg(feature = \"test-fakes\")]\nfn fake() {}\n\nconst ENDPOINT_VAR: &str = \"KURAMA_FEDERATION_ENDPOINT\";\n",
        "#[cfg(feature = \"test-fakes\")]\nfn fake() {\n    let _ = 1;\n}\n\npub(crate) async fn endpoint() {\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
        "fn endpoint() {\n    #[cfg(feature = \"test-fakes\")]\n    fn fake() {}\n    let _ = 1;\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
        // A shipped build compiles `any(..)` whenever its other half holds.
        "fn endpoint() {\n    #[cfg(any(feature = \"test-fakes\", unix))]\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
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
        "#[cfg(feature = \"test-fakes\")]\npub(crate) const unsafe fn fake() {\n    if true {\n        let _ = 1;\n    }\n    let _ = std::env::var(\"KURAMA_TEST_SSM_ENDPOINT\");\n}\n",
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
