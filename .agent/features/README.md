# Feature map

One file per feature, `<feature>.toml`, holding a single `[<feature>]`
table. A feature is added by adding a file, so two branches adding
different features never touch the same one. `tests/architecture/` and
`cargo xtask doctor` fail when a file name and its table disagree, or when
two files declare the same feature.

# This is the only hand-written metadata in the repository. It is validated by
# tests/architecture/ (every path exists, every scenario exists, every source
# file belongs to a feature) and by `cargo xtask doctor` (every test filter
# matches at least one test), and read by `cargo xtask map|impact|verify`.
#
#   summary    one line, what the feature does for the user
#   entry      the file to read first
#   docs       documents that narrate the feature's flow; `map` prints them first
#   files      files or directory prefixes (ending in "/") that implement it
#   tests      substring filters: scripts/dev-analytics.sh test --features test-fakes -- <filters>
#   scenarios  test names under tests/scenarios/ (runtime verification)
#   notes      what runtime verification does not cover yet
#
# The features a feature depends on are not written here: `map` and `impact`
# read them off the imports of its src/ files (xtask/src/deps.rs), leaving out
# the imports of the registration hubs (cli-entry, errors). For a src/ change
# `impact` walks the importers and takes one dependency step; for any other
# file it follows the dependencies transitively, and a file of
# verification-harness, which every scenario runs on, selects every feature
# that has a scenario.
