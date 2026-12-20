//! The declared cases: one test per `tests/cases/<feature>/<id>.toml`, named
//! `<id>`, found when this binary runs (#85). Adding, editing or renaming a
//! case needs no generated file and no rebuild. libtest-mimic gives the cases
//! the filters, `--exact`, `--list` and `--ignored` of any test binary, so
//! `cargo test --test cases <id>` runs one. A `.toml` directly under
//! `tests/cases/` is a declaration ARCH-047 reads, not a case.
//!
//! Every case runs the binary against the fake session cache, token store
//! and endpoints `test-fakes` compiles in, so without the feature each one is
//! ignored; `cargo xtask verify` always builds with it.

use std::path::{Path, PathBuf};

use libtest_mimic::{Arguments, Trial};

// The scenario binary uses the rest of the harness, and its own unit tests.
#[allow(unused)]
#[path = "support/mod.rs"]
mod support;

fn main() {
    let (filters, rest) = split_filters(std::env::args());
    let mut args = Arguments::from_iter(rest);
    // libtest reads RUST_TEST_THREADS and libtest-mimic does not. The real
    // layer sets it to 1: cases that share an MFA device must not spend the
    // same one-time code at once.
    if args.test_threads.is_none() {
        args.test_threads = std::env::var("RUST_TEST_THREADS")
            .ok()
            .and_then(|threads| threads.parse().ok());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let trials = case_files(root)
        .into_iter()
        .filter(|(id, _)| {
            filters.is_empty()
                || filters.iter().any(|filter| {
                    if args.exact {
                        id == filter
                    } else {
                        id.contains(filter.as_str())
                    }
                })
        })
        .map(|(id, path)| {
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            Trial::test(id, move || {
                let text = std::fs::read_to_string(&path)
                    .map_err(|error| format!("{relative}: {error}"))?;
                support::cases::run_case(&text, &relative);
                Ok(())
            })
            .with_ignored_flag(!cfg!(feature = "test-fakes"))
        })
        .collect();
    libtest_mimic::run(&args, trials).exit();
}

/// The filters out of the arguments, and the rest for libtest-mimic. libtest
/// takes any number of filters and libtest-mimic one, while `cargo xtask
/// verify` passes many (`--exact a b c`), so they are applied here.
fn split_filters(mut args: impl Iterator<Item = String>) -> (Vec<String>, Vec<String>) {
    const TAKES_A_VALUE: [&str; 6] = [
        "-Z",
        "--test-threads",
        "--logfile",
        "--skip",
        "--color",
        "--format",
    ];
    let mut rest: Vec<String> = args.next().into_iter().collect();
    let mut filters = Vec::new();
    while let Some(arg) = args.next() {
        if TAKES_A_VALUE.contains(&arg.as_str()) {
            rest.push(arg);
            rest.extend(args.next());
        } else if arg.starts_with('-') {
            rest.push(arg);
        } else {
            filters.push(arg);
        }
    }
    (filters, rest)
}

/// Every case as its id and its path, in path order: the `.toml` files one
/// level down, in the feature directories.
fn case_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut cases = Vec::new();
    let features = std::fs::read_dir(root.join("tests/cases"))
        .expect("tests/cases/")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    for dir in features {
        for path in std::fs::read_dir(&dir)
            .expect("a feature directory under tests/cases/")
            .flatten()
            .map(|entry| entry.path())
        {
            if path.extension().is_some_and(|ext| ext == "toml")
                && let Some(id) = path.file_stem()
            {
                cases.push((id.to_string_lossy().into_owned(), path.clone()));
            }
        }
    }
    cases.sort_by(|a, b| a.1.cmp(&b.1));
    cases
}
