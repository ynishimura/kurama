#!/usr/bin/env bash
# Fail when HEAD changes what `kurama inventory` enumerates (the commands and
# their options, the config keys, the secret schemes, the client kinds) but
# not the `Unreleased` section of CHANGELOG.md (#81). Help text, the source
# notes and the version are left out of the comparison.
#
# usage: .github/changelog-check.sh BASE
#
# Where that section did not change, it builds kurama at HEAD and at the merge
# base with BASE in this checkout, so the working tree must be clean; it checks
# out the branch (or commit) it started on again at the end.
# The pull request label `no-changelog` skips the check in changelog.yml.
set -euo pipefail

base_ref=${1:?usage: .github/changelog-check.sh BASE}
head=$(git rev-parse HEAD)
start=$(git symbolic-ref --quiet --short HEAD || echo "$head")
base=$(git merge-base "$base_ref" "$head")
scratch=$(mktemp -d)
trap 'git checkout --quiet "$start"; rm -rf "$scratch"' EXIT

if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "changelog-check: the working tree has changes; commit or stash them first" >&2
  exit 2
fi

# One line per thing the inventory enumerates, sorted, so a diff reads as
# what was added and removed.
inventory() {
  # A revision whose default build links the DuckDB library the script
  # fetches names it in .cargo/config.toml; an older one builds it bundled.
  if grep -q DUCKDB_LIB_DIR .cargo/config.toml; then
    scripts/dev-analytics.sh env >/dev/null
  fi
  cargo build --locked --quiet --bin kurama
  ./target/debug/kurama inventory | jq -r '
    def vals: if (.values | length) > 0 then " [\(.values | join(","))]" else "" end;
    [ (.commands[] | .path as $path
        | "command \($path)",
          (.arguments[] | "option \($path) \(if .long then "--\(.long)" else .id end)\(if .short then " -\(.short)" else "" end)\(vals)")),
      (.config.keys[] | "config \(.section) \(.key) \(.kind)\(vals)"),
      (.secret_schemes.values[] | "secret scheme \(.)"),
      (.client_kinds.values[] | "client kind \(.)")
    ] | sort[]'
}

unreleased() {
  git show "$1:CHANGELOG.md" | awk '/^## Unreleased/ { on = 1; next } /^## / { on = 0 } on'
}

if [ "$(unreleased "$base")" != "$(unreleased "$head")" ]; then
  echo "changelog-check: Unreleased in CHANGELOG.md changed; nothing to compare"
  exit 0
fi

inventory >"$scratch/head.txt"
git checkout --quiet --detach "$base"
inventory >"$scratch/base.txt"

if cmp -s "$scratch/base.txt" "$scratch/head.txt"; then
  echo "changelog-check: the inventory is the same as at ${base:0:8}; no entry needed"
  exit 0
fi
echo "changelog-check: this change alters what \`kurama inventory\` enumerates, but CHANGELOG.md has no new entry under Unreleased." >&2
echo "Add one, or label the pull request no-changelog when no user sees the change. What changed:" >&2
comm -13 "$scratch/base.txt" "$scratch/head.txt" | sed 's/^/  + /' >&2
comm -23 "$scratch/base.txt" "$scratch/head.txt" | sed 's/^/  - /' >&2
exit 1
