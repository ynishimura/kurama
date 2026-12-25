//! The imports of `src/`: which files import a file, the graph `impact`
//! walks from a changed file, and which features each feature's code
//! imports, the dependencies `impact` and `map` follow.
//!
//! Every `crate::` / `super::` / `self::` path of `src/` code -- `use` trees
//! expanded, `pub use` re-exports followed -- resolves to the file it names,
//! and the file to the features that claim it. The dependencies were once
//! written by hand in `.agent/features/` and held to the imports by a test,
//! after one was missed with every gate green (`local-analytics` read
//! `limits.rs` of `api-explorer`); read off the imports, they cannot drift.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::{FeatureMap, feature_owns_file, root, rust_files};

/// The features every other feature registers with: the dispatch table, the
/// clap definition and the error classification name every command and every
/// error type, while their own scenarios run none of that code. An import
/// from one of their files is a registration, not a dependency.
pub(crate) const REGISTRATION_HUBS: [&str; 2] = ["cli-entry", "errors"];

/// Each feature, with the features whose files its production code imports.
pub(crate) type Dependencies = BTreeMap<String, BTreeSet<String>>;

/// The dependencies the imports of `src/` production code give: an import is
/// an edge from each feature that claims the importing file to every other
/// feature that claims the imported one. A registration hub's imports give
/// none: they register every feature, and following them would select every
/// feature for any change.
pub(crate) fn dependencies(features: &FeatureMap) -> Dependencies {
    let owners = |file: &str| -> Vec<&String> {
        features
            .iter()
            .filter(|(_, feature)| feature_owns_file(feature, file))
            .map(|(name, _)| name)
            .collect()
    };
    let mut dependencies = Dependencies::new();
    for path in rust_files(&root().join("src")) {
        let Some(code) = production_code(&path) else {
            continue;
        };
        let file = path.strip_prefix(root()).unwrap().display().to_string();
        let importers: Vec<&String> = owners(&file)
            .into_iter()
            .filter(|name| !REGISTRATION_HUBS.contains(&name.as_str()))
            .collect();
        if importers.is_empty() {
            continue;
        }
        let module = module_of(&file);
        for named in named_paths(&code) {
            let Some(target) = module_file(&named, &module, 0) else {
                continue;
            };
            if target == file {
                continue;
            }
            let imported = owners(&target);
            for importer in &importers {
                for name in imported.iter().filter(|name| *name != importer) {
                    dependencies
                        .entry((*importer).clone())
                        .or_default()
                        .insert((*name).clone());
                }
            }
        }
    }
    dependencies
}

/// Every `src/` file, with the `src/` files that import it: the reverse of
/// the import graph, tests included, because a test in the importing file is
/// one that can notice the change. `impact` walks it from a changed file to
/// every file whose code can run the change.
pub(crate) fn importers() -> BTreeMap<String, BTreeSet<String>> {
    let mut importers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in rust_files(&root().join("src")) {
        let Ok(code) = std::fs::read_to_string(&path) else {
            continue;
        };
        let file = path.strip_prefix(root()).unwrap().display().to_string();
        // A `<name>_tests.rs` is the `mod tests` of the file that includes it.
        let module = match crate::including_module(&file) {
            Some(parent) => {
                let mut module = module_of(&parent);
                module.push("tests".to_string());
                module
            }
            None => module_of(&file),
        };
        for named in named_paths(&code) {
            if let Some(target) = module_file(&named, &module, 0)
                && target != file
            {
                importers.entry(target).or_default().insert(file.clone());
            }
        }
    }
    importers
}

/// Source text before the test module; test-only files are skipped.
pub(crate) fn production_code(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy();
    if name == "tests.rs" || name.ends_with("_tests.rs") {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    let cut = test_module_start(&content).unwrap_or(content.len());
    Some(content[..cut].to_string())
}

/// Where `#[cfg(test)] mod name {` begins, allowing attributes between the two.
/// Neither a test-only item in the middle of a file nor `mod name;`, whose tests
/// are in another file, is the end of the production code.
fn test_module_start(content: &str) -> Option<usize> {
    let attributes = content.match_indices("#[cfg(test)]");
    attributes.map(|(start, _)| start).find(|start| {
        let mut lines = content[*start..].lines().skip(1).map(str::trim);
        let item = lines.find(|line| !line.starts_with("#[") && !line.starts_with("//"));
        item.is_some_and(|line| line.starts_with("mod ") && line.ends_with('{'))
    })
}

/// The module path of a file: `src/a/b.rs` is `a::b`, `src/a/mod.rs` is `a`,
/// and the crate root is empty.
fn module_of(file: &str) -> Vec<String> {
    let stem = file
        .strip_prefix("src/")
        .and_then(|rest| rest.strip_suffix(".rs"))
        .unwrap_or_default();
    let stem = stem.strip_suffix("/mod").unwrap_or(stem);
    if stem == "lib" || stem == "main" {
        return Vec::new();
    }
    stem.split('/').map(str::to_string).collect()
}

/// The paths a source names: every `use` tree expanded (`a::{b::c, d}` is
/// `a::b::c` and `a::d`), plus every `crate::` / `super::` / `self::` path
/// written inline. Comments and string literals are dropped first, so a
/// path in prose is not an import.
fn named_paths(code: &str) -> Vec<String> {
    let code = without_comments_and_strings(code);
    let mut paths = Vec::new();
    let mut rest = String::new();
    let mut offset = 0;
    while let Some(found) = code[offset..].find("use ") {
        let start = offset + found;
        let at_word_start = start == 0
            || !code[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let Some(end) = code[start..].find(';') else {
            break;
        };
        if at_word_start {
            rest.push_str(&code[offset..start]);
            let tree: String = code[start + "use ".len()..start + end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            paths.extend(expand_use_tree(&tree));
        } else {
            rest.push_str(&code[offset..start + end]);
        }
        offset = start + end;
    }
    rest.push_str(&code[offset..]);
    for prefix in ["crate::", "super::", "self::", "kurama::"] {
        let mut from = 0;
        while let Some(found) = rest[from..].find(prefix) {
            let start = from + found;
            let preceded_by_word = rest[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':');
            let end = rest[start..]
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                .map_or(rest.len(), |length| start + length);
            if !preceded_by_word {
                paths.push(rest[start..end].trim_end_matches(':').to_string());
            }
            from = end;
        }
    }
    paths
}

/// `a::{b::c, d as e}` -> `a::b::c`, `a::d`. A `*` names the module itself.
fn expand_use_tree(tree: &str) -> Vec<String> {
    let tree = tree.trim();
    if let Some(inner) = tree.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        let mut parts = Vec::new();
        let mut depth = 0;
        let mut current = String::new();
        for character in inner.chars() {
            match character {
                '{' => depth += 1,
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    parts.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            }
            current.push(character);
        }
        parts.push(current);
        return parts
            .iter()
            .filter(|part| !part.trim().is_empty())
            .flat_map(|part| expand_use_tree(part))
            .collect();
    }
    if let Some((head, rest)) = tree.split_once('{') {
        let head = head.trim();
        return expand_use_tree(&format!("{{{rest}"))
            .into_iter()
            .map(|path| format!("{head}{path}"))
            .collect();
    }
    let path = tree.split(" as ").next().unwrap_or(tree).trim();
    let path = path.strip_suffix("::*").unwrap_or(path);
    let path = path
        .strip_prefix("pub(crate) ")
        .or_else(|| path.strip_prefix("pub "))
        .unwrap_or(path);
    vec![path.to_string()]
}

/// The source with its comments and string literals blanked, so that a path
/// in a doc comment or a message is not read as an import.
fn without_comments_and_strings(code: &str) -> String {
    let characters: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len());
    let mut index = 0;
    while index < characters.len() {
        let (c, next) = (characters[index], characters.get(index + 1).copied());
        if c == '/' && next == Some('/') {
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
        } else if c == '/' && next == Some('*') {
            index += 2;
            while index + 1 < characters.len()
                && !(characters[index] == '*' && characters[index + 1] == '/')
            {
                index += 1;
            }
            index += 2;
        } else if c == '"' {
            index += 1;
            while index < characters.len() && characters[index] != '"' {
                if characters[index] == '\\' {
                    index += 1;
                }
                index += 1;
            }
            index += 1;
            out.push_str("\"\"");
        } else if c == 'r' && (next == Some('"') || next == Some('#')) && {
            let hashes = characters[index + 1..]
                .iter()
                .take_while(|c| **c == '#')
                .count();
            characters.get(index + 1 + hashes) == Some(&'"')
        } {
            let hashes = characters[index + 1..]
                .iter()
                .take_while(|c| **c == '#')
                .count();
            let closing: String = std::iter::once('"')
                .chain("#".repeat(hashes).chars())
                .collect();
            let start = index + 2 + hashes;
            let remainder: String = characters[start..].iter().collect();
            let length = remainder
                .find(&closing)
                .map_or(remainder.len(), |at| at + closing.len());
            index = start + length;
            out.push_str("\"\"");
        } else if c == '\''
            && (next == Some('\\') && characters.get(index + 3) == Some(&'\'')
                || next.is_some() && characters.get(index + 2) == Some(&'\''))
        {
            // A char literal; a lifetime is a quote followed by a word.
            index += if next == Some('\\') { 4 } else { 3 };
            out.push_str("' '");
        } else {
            out.push(c);
            index += 1;
        }
    }
    out
}

/// The file a module path names, from the module the path is written in.
/// `crate::a::b::Item` is the longest prefix that is a file, `src/a/b.rs` or
/// `src/a/b/mod.rs`; a segment left over is looked up among that file's
/// `pub use` re-exports, so `crate::domain::types::Credentials` lands in
/// `credentials.rs` and not in the `mod.rs` that re-exports it. A path into
/// another crate is `None`.
fn module_file(path: &str, module: &[String], depth: usize) -> Option<String> {
    let mut segments: Vec<String> = path
        .split("::")
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect();
    let first = segments.first()?.clone();
    let mut base: Vec<String> = match first.as_str() {
        "crate" | "kurama" => Vec::new(),
        "self" => module.to_vec(),
        "super" => {
            let mut base = module.to_vec();
            while segments.first().is_some_and(|s| s == "super") {
                base.pop();
                segments.remove(0);
            }
            base
        }
        _ => {
            // A bare path is a child module of this one, or another crate.
            let child = module_dir(module).join(&first);
            if child.with_extension("rs").is_file() || child.join("mod.rs").is_file() {
                module.to_vec()
            } else {
                return None;
            }
        }
    };
    if matches!(first.as_str(), "crate" | "kurama" | "self") {
        segments.remove(0);
    }
    base.extend(segments);
    // A module is snake_case; an item (`Credentials`, `INPUT_LIST`) is not,
    // and the file system here is case-insensitive.
    let modules = base
        .iter()
        .take_while(|segment| {
            segment
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .count();
    for length in (0..=modules).rev() {
        let candidate = if length == 0 {
            String::from("src/lib.rs")
        } else {
            format!("src/{}.rs", base[..length].join("/"))
        };
        let directory = if length == 0 {
            String::new()
        } else {
            format!("src/{}/mod.rs", base[..length].join("/"))
        };
        let file = [candidate, directory]
            .into_iter()
            .find(|file| !file.is_empty() && root().join(file).is_file());
        let Some(file) = file else {
            continue;
        };
        if let Some(item) = base.get(length)
            && depth < 3
            && let Some(reexport) = reexported_path(&file, item)
        {
            let tail = base[length + 1..].join("::");
            let full = if tail.is_empty() {
                reexport
            } else {
                format!("{reexport}::{tail}")
            };
            if let Some(found) = module_file(&full, &module_of(&file), depth + 1) {
                return Some(found);
            }
        }
        return Some(file);
    }
    None
}

/// The directory a module's child modules live in.
fn module_dir(module: &[String]) -> PathBuf {
    let mut dir = root().join("src");
    for segment in module {
        dir = dir.join(segment);
    }
    dir
}

/// The path `pub use` gives `item` in `file`, when it re-exports one.
fn reexported_path(file: &str, item: &str) -> Option<String> {
    let code = production_code(&root().join(file))?;
    let code = without_comments_and_strings(&code);
    let mut offset = 0;
    while let Some(found) = code[offset..].find("pub use ") {
        let start = offset + found;
        let end = code[start..].find(';')?;
        let tree: String = code[start + "pub use ".len()..start + end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for path in expand_use_tree(&tree) {
            if path.rsplit("::").next() == Some(item) {
                return Some(path);
            }
        }
        offset = start + end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_features;

    /// The edge a hand-written list once missed, with every gate green, is
    /// read off the import: `local-analytics` reads `limits.rs` of
    /// `api-explorer`. The hubs import every feature to register it and
    /// depend on none, and no feature depends on itself.
    #[test]
    fn a_feature_depends_on_the_features_its_code_imports() {
        let dependencies = dependencies(&load_features().unwrap());

        assert!(
            dependencies
                .get("local-analytics")
                .is_some_and(|names| names.contains("api-explorer")),
            "{dependencies:#?}"
        );
        for hub in REGISTRATION_HUBS {
            assert_eq!(dependencies.get(hub), None, "{dependencies:#?}");
        }
        for (name, names) in &dependencies {
            assert!(!names.contains(name), "{name} depends on itself");
        }
    }

    /// `src/domain/types/database.rs` imports `super::limits`. That import
    /// is an edge from each owner of the importing file to every other owner
    /// of the imported one, and none from a hub.
    #[test]
    fn an_import_is_an_edge_from_each_owner_but_a_hub() {
        let feature = |files: &[&str]| -> crate::Feature {
            toml::from_str(&format!(
                "summary = \"\"\nentry = \"{}\"\nfiles = {files:?}\n",
                files[0]
            ))
            .unwrap()
        };
        let database = "src/domain/types/database.rs";
        let limits = "src/domain/types/limits.rs";
        let mut features: FeatureMap = [
            ("database".to_string(), feature(&[database])),
            ("cli-entry".to_string(), feature(&[database])),
            ("limits".to_string(), feature(&[limits])),
        ]
        .into();

        let derived = dependencies(&features);
        assert_eq!(
            derived,
            Dependencies::from([("database".into(), BTreeSet::from(["limits".into()]))])
        );

        // A feature that claims both files is the importer's neighbour too.
        features.insert("both".into(), feature(&[database, limits]));
        assert_eq!(
            dependencies(&features),
            Dependencies::from([
                (
                    "database".into(),
                    BTreeSet::from(["both".into(), "limits".into()])
                ),
                ("both".into(), BTreeSet::from(["limits".into()])),
            ])
        );
    }

    #[test]
    fn a_use_tree_expands_to_one_path_per_leaf() {
        assert_eq!(
            expand_use_tree(
                "crate::domain::{functions::parquet_advice, types::{dataset::{DataError, Foo}, limits::INPUT_LIST}}"
            ),
            [
                "crate::domain::functions::parquet_advice",
                "crate::domain::types::dataset::DataError",
                "crate::domain::types::dataset::Foo",
                "crate::domain::types::limits::INPUT_LIST",
            ]
        );
        assert_eq!(
            expand_use_tree("super::executor::Error as E"),
            ["super::executor::Error"]
        );
        assert_eq!(expand_use_tree("super::*"), ["super"]);
    }

    #[test]
    fn a_path_in_a_comment_or_a_string_is_not_an_import() {
        let code = "//! see crate::domain::types::limits\n\
                    use crate::domain::functions::export; // crate::shell::x\n\
                    fn f() { let s = \"crate::adapters::y\"; let c = '\"'; crate::console::progress(s) }\n";

        assert_eq!(
            named_paths(code),
            [
                "crate::domain::functions::export",
                "crate::console::progress"
            ]
        );
    }

    /// The re-export is what makes `crate::domain::types::Credentials` the code
    /// of `assume-role` rather than of whoever claims `types/mod.rs`.
    #[test]
    fn a_re_exported_item_resolves_to_the_file_that_defines_it() {
        assert_eq!(
            module_file("crate::domain::types::Credentials", &[], 0).as_deref(),
            Some("src/domain/types/credentials.rs")
        );
        assert_eq!(
            module_file("crate::domain::types::limits::INPUT_LIST", &[], 0).as_deref(),
            Some("src/domain/types/limits.rs")
        );
        assert_eq!(
            module_file(
                "super::limits",
                &["domain".into(), "types".into(), "database".into()],
                0
            )
            .as_deref(),
            Some("src/domain/types/limits.rs")
        );
        assert_eq!(module_file("std::fs", &[], 0), None);
    }
}
