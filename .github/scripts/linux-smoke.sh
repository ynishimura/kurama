#!/usr/bin/env bash
# Run a local release binary without inheriting profiles, tokens or a TTY.
set -euo pipefail
binary=$(realpath "${1:?pass the path to the extracted kurama binary}")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
run() {
    timeout 15s env -i HOME="$work" PATH=/usr/bin:/bin "$binary" "$@" </dev/null
}

uname -m
getconf GNU_LIBC_VERSION
cat /etc/os-release
run --version
run agent --json | jq -e 'type == "object"' >/dev/null
status=0
run >out 2>err || status=$?
[[ $status == 2 && ! -s out ]]
grep -q '^error\[TERMINAL_REQUIRED\]' err

printf 'amount\n2\n3\n' >sample.csv
run data sample.csv --query 'SELECT count(*) AS n FROM data' --json |
    jq -e '.rows == [["2"]] and .truncated == false' >/dev/null

run init zsh >init.zsh
timeout 15s env -i HOME="$work" PATH=/usr/bin:/bin zsh -fc '
    autoload -Uz compinit && compinit -i -D && source ./init.zsh &&
    (( $+functions[kurama] )) && [[ ${_comps[kurama]} == _kurama ]] &&
    kurama --version
' </dev/null
