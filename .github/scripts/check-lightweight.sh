#!/usr/bin/env bash
# The lightweight binary must not need DuckDB, credentials or a valid config.
set -euo pipefail
binary=$(realpath "${1:?path to the lightweight executable}")
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
run() {
    timeout 15s env -i HOME="$work" PATH=/usr/bin:/bin "$binary" "$@" </dev/null
}
run agent --json | jq -e '.commands | has("db") and has("s3") and has("api") and (has("data") | not)' >/dev/null
run db --help >/dev/null
run init bash >/dev/null
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"tools/list"}' |
    timeout 15s env -i HOME="$work" PATH=/usr/bin:/bin "$binary" mcp |
    jq -e '[.result.tools[].name] | index("query_db") != null and index("query_data") == null' >/dev/null
mkdir -p .config/kurama
echo 'bad = [' >.config/kurama/config.toml
status=0
run data --request - --json >out 2>err || status=$?
[[ $status == 2 && ! -s out ]]
jq -e 'tostring | contains("DATA_INVALID") and contains("analytics")' err >/dev/null
