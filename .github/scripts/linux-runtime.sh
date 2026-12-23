#!/usr/bin/env bash
# Exercise the PR binary on Ubuntu, with fake services and an isolated HOME.
set -euo pipefail
stamp=$(mktemp)
trap 'rm -f -- "$stamp"' EXIT
test_command=(cargo test --locked --features bundled-duckdb,test-fakes)

"${test_command[@]}" --test shell_integration_test
scenarios=(
    cli_without_arguments_opens_tui_in_terminal
    cli_non_interactive_on_a_pty_exits_2_instead_of_opening_the_tui
    tui_terminal_initialization_failure_restores_terminal
    tui_enter_assumes_the_role_and_hands_credentials_to_the_wrapper
)
"${test_command[@]}" --test scenarios -- "${scenarios[@]}"

cases=(
    init_bash_prints_the_wrapper_without_reading_config
    cli_without_command_or_terminal_exits_2_with_hint
    uc11_second_run_reuses_the_cached_mfa_session
    session_cache_logout_all_requires_fresh_session
    oauth_login_device_code_without_a_terminal_is_refused_before_any_request
    oauth_client_credentials_token_runs_without_a_terminal
    onepassword_an_exported_token_wins_over_the_keychain
    api_401_gets_a_new_token_and_retries_once
    data_local_query_preserves_decimal_and_scans_all_rows
)
"${test_command[@]}" --test cases -- --exact "${cases[@]}"

# Cargo accepts filters that match nothing. Require a fresh report per test.
for name in "${scenarios[@]}" "${cases[@]}"; do
    [[ "${CARGO_TARGET_DIR:-target}/agent/scenarios/$name.json" -nt "$stamp" ]] || {
        echo "Missing scenario report for $name" >&2
        exit 1
    }
done
