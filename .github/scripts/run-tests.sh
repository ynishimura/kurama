#!/usr/bin/env bash
# One part of the tests of a pull request, on Ubuntu:
#   run-tests.sh FEATURES cases|scenarios N/PARTS   every PARTS-th of them, from the N-th
#   run-tests.sh FEATURES rest                      every other test of the package
# Together the parts run each test once.
set -euo pipefail
target=$2
run=(cargo test --locked --features "$1")
if [[ $target == rest ]]; then
    targets=(--lib --bins)
    for path in tests/*.rs tests/*/main.rs; do
        name=${path#tests/}
        name=${name%/main.rs}
        name=${name%.rs}
        [[ $name == cases || $name == scenarios ]] || targets+=(--test "$name")
    done
else
    targets=(--test "$target")
fi

# The tests of the shell wrapper run a real zsh. It arrives while cargo builds.
log=$(mktemp)
(sudo apt-get update && sudo apt-get install -y zsh) >"$log" 2>&1 &
zsh=$!
"${run[@]}" "${targets[@]}" --no-run
wait "$zsh" || { cat "$log" >&2; exit 1; }

if [[ $target == rest ]]; then
    "${run[@]}" "${targets[@]}"
    "${run[@]}" --doc
    exit
fi
list=$("${run[@]}" "${targets[@]}" -- --list)
mapfile -t names < <(sed -n 's/: test$//p' <<<"$list" |
    awk -v n="${3%/*}" -v parts="${3#*/}" 'NR % parts == n % parts')
[[ ${#names[@]} -gt 0 ]] || { echo "No test of $target in part $3" >&2; exit 1; }
"${run[@]}" "${targets[@]}" -- --exact "${names[@]}"
