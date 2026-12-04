//! ARCH-039: `rules.toml`, the list in `main.rs` and the tests name the same
//! rules. Every check and fixture the registry names is a test function of
//! its file, found by parsing (`test_index.rs`); every exemption is a `const`
//! of its file and every document a file; every test under
//! `tests/architecture/` is named by exactly one rule; and every id is
//! `ARCH-NNN`, used once and listed in `main.rs`.

use std::collections::{BTreeMap, BTreeSet};

use crate::support::{root, rust_files};
use crate::test_index::{relative_path, test_definitions_in};

const REGISTRY: &str = "tests/architecture/rules.toml";
const RULE_LIST: &str = "tests/architecture/main.rs";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    rule: Vec<Rule>,
}

/// One `[[rule]]`; the header of `rules.toml` says what each key holds.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    #[expect(
        dead_code,
        reason = "a person reads it; declared so that an unknown key is refused"
    )]
    summary: String,
    #[serde(default)]
    method: Method,
    limits: Option<String>,
    checks: Vec<String>,
    #[serde(default)]
    docs: Vec<String>,
    #[serde(default)]
    exemptions: Vec<String>,
    #[serde(default)]
    violating_fixtures: Vec<String>,
    #[serde(default)]
    passing_fixtures: Vec<String>,
}

/// How a rule's checks read the source.
#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    #[default]
    Text,
    Syntax,
}

/// The test functions of each file read so far; `None` when it is not
/// readable.
type Tests = BTreeMap<String, Option<BTreeSet<String>>>;

#[test]
fn the_registry_the_rule_list_and_the_tests_name_the_same_rules() {
    let registry: Registry = toml::from_str(&read(REGISTRY).expect(REGISTRY))
        .unwrap_or_else(|e| panic!("{REGISTRY}: {e}"));
    let mut problems = Vec::new();

    let mut ids = BTreeSet::new();
    for rule in &registry.rule {
        if !is_rule_id(&rule.id) {
            problems.push(format!("{}: an id is ARCH- and three digits", rule.id));
        }
        if !ids.insert(rule.id.as_str()) {
            problems.push(format!("{}: the id is used by two rules", rule.id));
        }
    }
    let listed = listed_ids(&read(RULE_LIST).expect(RULE_LIST));
    for id in ids.iter().filter(|id| !listed.contains(**id)) {
        problems.push(format!(
            "{id}: in {REGISTRY} but not in the list in {RULE_LIST}"
        ));
    }
    for id in listed.iter().filter(|id| !ids.contains(id.as_str())) {
        problems.push(format!(
            "{id}: in the list in {RULE_LIST} but not in {REGISTRY}"
        ));
    }

    let mut tests = Tests::new();
    let mut owner = BTreeMap::new();
    for rule in &registry.rule {
        let id = rule.id.as_str();
        if rule.checks.is_empty() {
            problems.push(format!("{id}: names no check"));
        }
        match (&rule.method, &rule.limits) {
            (Method::Syntax, None) => {
                problems.push(format!("{id}: a syntax rule states its limits"))
            }
            (Method::Text, Some(_)) => {
                problems.push(format!("{id}: limits belong to a syntax rule"))
            }
            (Method::Syntax, Some(_)) | (Method::Text, None) => {}
        }
        for (field, references) in [
            ("checks", &rule.checks),
            ("violating_fixtures", &rule.violating_fixtures),
            ("passing_fixtures", &rule.passing_fixtures),
        ] {
            for reference in references {
                if let Some(why) = unresolved(reference, &mut tests) {
                    problems.push(format!("{id}: {field} names `{reference}`, {why}"));
                }
                if let Some(previous) = owner.insert(reference.as_str(), id) {
                    problems.push(format!(
                        "`{reference}` is named by both {previous} and {id}"
                    ));
                }
            }
        }
        for doc in rule.docs.iter().filter(|doc| !root().join(doc).is_file()) {
            problems.push(format!("{id}: docs names {doc}, which is not a file"));
        }
        for reference in &rule.exemptions {
            let declared = reference
                .split_once("::")
                .and_then(|(file, name)| Some(read(file)?.contains(&format!("const {name}:"))));
            if declared != Some(true) {
                problems.push(format!(
                    "{id}: exemptions names `{reference}`, which is not a const of that file"
                ));
            }
        }
    }

    for path in rust_files(&root().join("tests/architecture")) {
        let file = relative_path(&path);
        for name in tests_of(&file, &mut tests).expect("a file the walk found") {
            let reference = format!("{file}::{name}");
            if !owner.contains_key(reference.as_str()) {
                problems.push(format!("`{reference}` is a test no rule names"));
            }
        }
    }

    assert!(
        problems.is_empty(),
        "ARCH-039: {REGISTRY} and the tree disagree:\n{}",
        problems.join("\n")
    );
}

/// Why `reference`, a `<file>::<test>`, names no test function; `None` when
/// it names one.
fn unresolved(reference: &str, tests: &mut Tests) -> Option<String> {
    let Some((file, name)) = reference.split_once("::") else {
        return Some("which is not `<file>::<test>`".into());
    };
    match tests_of(file, tests) {
        None => Some(format!("but {file} is not readable")),
        Some(names) if !names.contains(name) => {
            Some(format!("but {file} has no test function {name}"))
        }
        Some(_) => None,
    }
}

/// The test functions of `file`, each file parsed once.
fn tests_of<'a>(file: &str, tests: &'a mut Tests) -> Option<&'a BTreeSet<String>> {
    tests
        .entry(file.to_string())
        .or_insert_with(|| {
            let source = read(file)?;
            let definitions =
                test_definitions_in(file, &source).unwrap_or_else(|e| panic!("{file}: {e}"));
            Some(definitions.into_iter().map(|test| test.name).collect())
        })
        .as_ref()
}

fn read(file: &str) -> Option<String> {
    std::fs::read_to_string(root().join(file)).ok()
}

fn is_rule_id(id: &str) -> bool {
    id.strip_prefix("ARCH-")
        .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// The ids the `//!` list of `main.rs` names, one per line that starts with
/// one.
fn listed_ids(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .filter_map(|line| line.trim_start().get(..8))
        .filter(|id| is_rule_id(id))
        .map(str::to_string)
        .collect()
}
