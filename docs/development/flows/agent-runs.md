# Agent runs

How `KURAMA_AGENT` and the `[agent]` policy gate a run, and what the audit log records.

Agent runs: `KURAMA_AGENT` (anything but empty or `0`) marks a run as an
agent's (`src/shell/agent_policy.rs`). The `[agent]` policy
(`src/domain/functions/agent_policy.rs`, `[api.<name>.agent]` replacing
its keys) refuses an `api` request, a `db --commit` and `exec`'s full
permissions as `AGENT_POLICY_DENIED` before any credential is read, unless
`--confirm`; `console --no-browser`, whose URL signs its holder in to the
console, is refused whatever the policy says. `src/shell/cli/mod.rs` opens one audit entry per `api`,
`exec`, `db` and `data` run (`src/shell/audit.rs`), the commands note the
method and optional unexpanded OpenAPI route, the status and the SQL fingerprint, and
the entry is appended to `~/.local/state/kurama/audit.jsonl` when the run
ends -- or before `exec` replaces kurama. A write failure is a warning.
The harness holds every audit line to the fields `AuditEntry` names.

`diagnose --sample` takes no ARN. It runs the production policy and event
projection against a synthetic role and history. It skips bootstrap and
audit, and has no AWS adapter. A wrong account and a different local UID
are separate refusals. Neither demonstrates an independent approval flow.
The live `diagnose ARN` command always checks `[agent.step_functions]`. Its only MCP
entry is an explicitly selected stdio tool. Both paths call the same CLI.
`domain/functions/step_functions.rs` compares the effective UID and role
profile with the configured machine and execution ARN. Only an authorized
request can reach `adapters/aws/step_functions.rs`. It assumes that role,
checks the description, and reads one reverse-ordered page without execution
data. `classify_refusal` reads the type of a refused read and drops its text.
Only the typed projection reaches the command. By default each
decision is audited with a caller UID and request ID. No raw ARN is logged.

To reproduce a trace without AWS, run
`cargo test --features test-fakes --test scenarios -- agent_policy_traces`.
The scenario checks the two signed reads after role assumption, then matches
each result to its own allowed audit entry using the generated request ID.
It covers both a linked state and an incomplete history.

Files: `cargo xtask map agent-policy` and `cargo xtask map audit`.
