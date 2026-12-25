//! `cargo xtask map` and `cargo xtask search`: the feature map with each
//! file's purpose line, and the public symbols of `src/` by name.

use std::collections::BTreeSet;
use std::path::Path;

use crate::deps::{dependencies, production_code};
use crate::features::{Feature, load_features};
use crate::impact::test_filters;
use crate::verify::{list_scenarios, scenario_name};
use crate::{DuckDb, root, rust_files};

/// `  - <purpose>`: the first sentence of the `//!` paragraph that opens a
/// Rust file (of `mod.rs` for a directory entry), or of the paragraph under a
/// Markdown document's title; empty for anything else.
fn module_doc(path: &str) -> String {
    let file = match path.strip_suffix('/') {
        Some(dir) => format!("{dir}/mod.rs"),
        None if path.ends_with(".rs") || path.ends_with(".md") => path.to_string(),
        None => return String::new(),
    };
    let Ok(content) = std::fs::read_to_string(root().join(&file)) else {
        return String::new();
    };
    let lines: Vec<&str> = if file.ends_with(".md") {
        content
            .lines()
            .skip_while(|line| line.starts_with('#') || line.trim().is_empty())
            .collect()
    } else {
        content
            .lines()
            .map_while(|line| line.strip_prefix("//!"))
            .collect()
    };
    let paragraph = lines
        .iter()
        .map(|line| line.trim())
        .take_while(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let sentence = match paragraph.find(". ") {
        Some(end) => &paragraph[..=end],
        None => paragraph.as_str(),
    };
    if sentence.is_empty() {
        String::new()
    } else {
        format!("  - {sentence}")
    }
}

pub(crate) fn map(named: &[String]) -> Result<(), String> {
    let features = load_features()?;
    let dependencies = dependencies(&features);
    let scenarios = list_scenarios(DuckDb::Prebuilt)?;
    let selected: Vec<(&String, &Feature)> = if named.is_empty() {
        features.iter().collect()
    } else {
        let find = |name| {
            features.get_key_value(name).ok_or_else(|| {
                format!(
                    "unknown feature `{name}`; known: {:?}",
                    features.keys().collect::<Vec<_>>()
                )
            })
        };
        named.iter().map(find).collect::<Result<_, _>>()?
    };
    for (name, feature) in selected {
        println!("[{name}] {}", feature.summary);
        println!(
            "  entry:     {}{}",
            feature.entry,
            module_doc(&feature.entry)
        );
        for doc in &feature.docs {
            println!("  docs:      {doc}{}", module_doc(doc));
        }
        for file in &feature.files {
            println!("  file:      {file}{}", module_doc(file));
        }
        println!("  tests:     {}", test_command(&test_filters(feature)));
        if let Some(names) = dependencies.get(name) {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            println!("  depends:   {}", names.join(", "));
        }
        let used_by: Vec<&str> = dependencies
            .iter()
            .filter(|(_, names)| names.contains(name))
            .map(|(other, _)| other.as_str())
            .collect();
        if !used_by.is_empty() {
            println!("  used by:   {}", used_by.join(", "));
        }
        for scenario in &feature.scenarios {
            let known = if scenarios.iter().any(|e| scenario_name(e) == scenario) {
                ""
            } else {
                "  (MISSING)"
            };
            println!("  scenario:  {scenario}{known}");
        }
        if let Some(notes) = &feature.notes {
            println!("  notes:     {notes}");
        }
        println!();
    }
    if named.is_empty() {
        let mapped: BTreeSet<&String> = features.values().flat_map(|f| &f.scenarios).collect();
        let unmapped: Vec<&str> = scenarios
            .iter()
            .map(|s| scenario_name(s))
            .filter(|s| !mapped.contains(&s.to_string()))
            .collect();
        println!("scenarios: {} (unmapped: {unmapped:?})", scenarios.len());
    }
    Ok(())
}

/// The tests of `filters`: plain cargo links the pinned DuckDB library, as
/// the gates do, so a hand run reuses their binaries.
pub(crate) fn test_command(filters: &[String]) -> String {
    format!("cargo test --features test-fakes -- {}", filters.join(" "))
}

#[derive(Debug)]
struct Symbol {
    kind: &'static str,
    name: String,
    path: String,
    line: usize,
    doc: String,
}

/// Public items declared in `src/` (production code only), by scanning
/// declarations. Enough to answer "does something like this already exist?".
pub(crate) fn search(pattern: Option<&str>) -> Result<(), String> {
    let pattern = pattern
        .ok_or("usage: cargo xtask search <PATTERN>")?
        .to_lowercase();
    let mut symbols: Vec<Symbol> = rust_files(&root().join("src"))
        .iter()
        .flat_map(|path| declared_symbols(path))
        .filter(|symbol| symbol.name.to_lowercase().contains(&pattern))
        .collect();
    symbols.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    for symbol in &symbols {
        println!(
            "{:<6} {:<40} {}:{}  {}",
            symbol.kind, symbol.name, symbol.path, symbol.line, symbol.doc
        );
    }
    println!("{} symbol(s) match `{pattern}`", symbols.len());
    Ok(())
}

fn declared_symbols(path: &Path) -> Vec<Symbol> {
    let Some(production) = production_code(path) else {
        return Vec::new();
    };
    let relative = path
        .strip_prefix(root())
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned();
    let mut doc_lines: Vec<String> = Vec::new();
    let mut symbols = Vec::new();
    for (index, line) in production.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(doc) = trimmed.strip_prefix("///") {
            doc_lines.push(doc.trim().to_string());
            continue;
        }
        if trimmed.starts_with("#[") {
            continue;
        }
        if let Some((kind, name)) = declaration(trimmed) {
            symbols.push(Symbol {
                kind,
                name,
                path: relative.clone(),
                line: index + 1,
                doc: doc_lines.first().cloned().unwrap_or_default(),
            });
        }
        doc_lines.clear();
    }
    symbols
}

fn declaration(line: &str) -> Option<(&'static str, String)> {
    let rest = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))?;
    let unqualified = ["const ", "async ", "unsafe "]
        .iter()
        .fold(rest, |rest, word| rest.strip_prefix(word).unwrap_or(rest));
    let rest = if unqualified.starts_with("fn ") {
        unqualified
    } else {
        rest
    };
    for (keyword, kind) in [
        ("fn ", "fn"),
        ("struct ", "struct"),
        ("enum ", "enum"),
        ("trait ", "trait"),
        ("type ", "type"),
        ("const ", "const"),
        ("static ", "static"),
    ] {
        if let Some(after) = rest.strip_prefix(keyword) {
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some((kind, name));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand run is plain cargo: the default build links the library the
    /// gates link, so it reuses their test binaries.
    #[test]
    fn the_test_command_is_plain_cargo_with_the_fakes() {
        assert_eq!(
            test_command(&["oauth_".to_string(), "token::".to_string()]),
            "cargo test --features test-fakes -- oauth_ token::"
        );
    }

    #[test]
    fn declaration_recognizes_public_items() {
        assert_eq!(
            declaration("pub fn generate_export_script("),
            Some(("fn", "generate_export_script".to_string()))
        );
        assert_eq!(
            declaration("pub async fn bootstrap() -> Result<Config> {"),
            Some(("fn", "bootstrap".to_string()))
        );
        assert_eq!(
            declaration("pub(crate) struct Foo {"),
            Some(("struct", "Foo".to_string()))
        );
        assert_eq!(
            declaration("pub const fn as_secs(self) -> i64 {"),
            Some(("fn", "as_secs".to_string()))
        );
        assert_eq!(
            declaration("pub const LIMIT: usize = 3;"),
            Some(("const", "LIMIT".to_string()))
        );
        assert_eq!(
            declaration("pub static TABS: [Tab; 6] = ["),
            Some(("static", "TABS".to_string()))
        );
        assert_eq!(declaration("fn private() {}"), None);
        assert_eq!(declaration("pub use foo::bar;"), None);
    }

    /// A `#[cfg(test)]` on one item in the middle of a file is not where its
    /// production code ends.
    #[test]
    fn symbols_after_a_test_only_item_are_listed() {
        for (file, symbol) in [
            ("src/domain/types/database.rs", "DbOperation"),
            ("src/shell/api_runtime.rs", "ensure_token"),
            // Below `#[cfg(test)] mod name;`, which another file holds.
            ("src/shell/tui/activity/mod.rs", "watch_audit_log"),
            ("src/shell/cli/commands/data_contract.rs", "DataStatusRow"),
        ] {
            let symbols = declared_symbols(&root().join(file));
            assert!(
                symbols.iter().any(|found| found.name == symbol),
                "{file} declares {symbol}: {symbols:?}"
            );
        }
    }

    /// A document a feature lists under `docs` is announced by the sentence
    /// under its title, the way a Rust file is by its `//!` line.
    #[test]
    fn a_document_is_described_by_the_paragraph_under_its_title() {
        assert_eq!(
            module_doc("docs/development/flows/secrets.md"),
            "  - How a configured secret reference is parsed, resolved once per process and classified when it fails."
        );
        assert_eq!(module_doc("docs/development/flows/no-such.md"), "");
    }
}
