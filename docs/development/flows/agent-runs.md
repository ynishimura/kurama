# Agent runs

How `KURAMA_AGENT` and the `[agent]` policy gate a run, and what the audit log records.

Agent runs: `KURAMA_AGENT` marks a run as an agent's, and so does what Claude Code
and Codex set on each command they run (`find_agent_mark`,
`src/domain/functions/agent_policy.rs`). Any value but an empty one counts, and none
undoes another. The `[agent]` policy
(`src/domain/functions/agent_policy.rs`, `[api.<name>.agent]` replacing
its keys) refuses an `api` request, a `db --commit` and the full
permissions of an AWS profile (`exec`, `env`, `console`) as `AGENT_POLICY_DENIED` before any
credential is read, unless the person at this Mac agrees; `console --no-browser`, whose
URL signs its holder in to the console, is refused whatever the policy says, and nobody
is asked.

A question (`src/domain/functions/approval_question.rs`) is the action in kurama's
words, then one line per thing the agent wrote or chose (for `api` first the section and
whose credential it uses, `call_words`), with what does not print written out and
the length bounded. What kurama refuses by itself it refuses before a question.
`ask_person` (`src/shell/approval.rs`) asks and notes the `Answer` for the audit log,
where a yes stays; a call `kurama mcp` started (`KURAMA_MCP_CALL_ID`) gets `Answer::Mcp`
without a question. `src/adapters/device_owner.rs` (and `device_owner.m`, which `build.rs`
compiles) shows the dialog of LocalAuthentication with the policy that takes Touch ID or
the login password. It looks first whether this process has a graphical session that has
the screen, whether that is locked and whether the Mac has a password, and ends the dialog
after 60 seconds. A build with `test-fakes` has `person_stand_in.rs` instead and cannot
open the dialog; a build without it reads no variable that answers.

`save_config` (`src/shell/approval.rs`) is how every command saves config.toml. In an
agent's run it compares the file before and after (`changed_rules`,
`src/adapters/config/agent.rs`) and asks before it writes where `[agent]` changed, a
section of an API that has rules of its own, an `allow_write = true`, `[audit]`, `[mcp]`
or `[obsidian]`. Where the file was one that kurama refuses, every section that changes
counts. The question has a line for each key of those sections that changes, under its
whole name (`changed_keys.rs`). `keep_key` writes without it: only a person at a terminal
pastes a key. A `--dry-run` has `foresee_question` instead, about the same `RuleChange`.
A table that is written as a list has no names for its values, so every read of the file
refuses it (`check_tables`, `src/adapters/config/known_keys.rs`). An edit of the file by
hand is not seen, nor another file that `KURAMA_CONFIG_PATH`, `HOME` or `XDG_CONFIG_HOME`
names.

macOS cuts a question after 512 UTF-16 units and says nothing of it. So
`src/domain/functions/approval_question.rs` makes none that is longer. A line is added
whole (`add`) where it says what the call is, where it goes or with whose credential: the
path of a request, a changed key. The others (`add_text`) are cut to one size, 400
characters down to none, and the rest is counted: the query, the parameters, the headers,
the body. A statement and a command keep 60 (`LEAST_OF_ACTION`), as they are what the
person agrees to, and fewer of several statements are shown before that. Where the least
of every line does not fit there is no question, nobody is asked
and the call is refused (`Answer::TooLong`). A dry run makes the same question to say
which it is (`check_question`). The stand-in of `test-fakes` fails on a longer one.

`ApiGate` holds the requests of one `kurama api` to the policy. It keeps the method,
the methods that headers name, the origin and the path the person last agreed to, and
asks again where a later request has another of them: an operation that moved, or a page
on another path.

An operation target is held to the policy once its description is loaded, and before that
where fetching it takes the credential (`src/shell/cli/commands/api_target.rs`).
`spec_loader` asks `check_before_fetch` when it is about to fetch the description
(`SpecAccess::Checked`), and hands it the cached copy, however old, also with
`--refresh-spec`. A target that says its method and path (`METHOD /path/{param}`
with the `-P` values, or a POST of the endpoint on GraphQL) is decided by them.
An `operationId` says neither, and the copy decides. Where the person would be asked,
input that the copy refuses is refused first (`RefusedByCopy`), unless `--refresh-spec`
says that the copy is old. A
refusal by it is `ApiError::CachedOperationDenied`, whose hint adds the command
that fetches the description, and an id it does not have is
`ApiError::OperationUndecided`. Whether the input of an
allowed call fits is for the fetched description to say, as the copy may be older than
the input. The request built from the loaded description is checked again: for an operation that has moved to a denied path the
person is asked then, after the fetch and before anything is sent.

`api --dry-run` says what an agent's run of the call is told, also to a person who
tries their rules. `decide_for_agent` (`src/shell/cli/commands/api_source.rs`)
asks the two checks that run makes, `check_sender` and `check_api_request`, and the
`ApiGate` for its question, so there is no second reading of the rules. The run can
still differ where it fetches a description with a credential: a dry run goes by the
cached copy.

`src/shell/cli/mod.rs` opens one audit entry per run of a command that uses a
connection (`contract` in `command.rs`, `src/shell/audit.rs`), the commands note the
method and optional unexpanded OpenAPI route, the status and the SQL fingerprint, and
the entry is appended to `~/.local/state/kurama/audit.jsonl` when the run
ends -- or before `exec` replaces kurama. `save_config` opens the one of a `config`
command that asks, under the rules of the file as it was. A write failure is a warning.
The harness holds every audit line to the fields `AuditEntry` names.

`diagnose --sample` takes no ARN. It runs the production policy and event
projection against a synthetic role and history. It skips bootstrap and
audit, and has no AWS adapter. A wrong account and a different local UID
are separate refusals. Neither demonstrates an independent approval flow.
The live `diagnose ARN` command always checks `[agent.step_functions]`. Its only MCP
entry is an explicitly selected stdio tool. Both paths call the same CLI.
`domain/functions/step_functions.rs` compares the effective UID and role
profile with the configured machine (`Policy::check_section`, which `config check`
asks too), then the execution ARN with that machine.
Where there is no section, `commands/allow_diagnosis.rs` asks a person at the
terminal: `Policy::for_execution` makes the section of each profile that passes the
same check, and the one the person agrees to is appended to config.toml.
Only an authorized request can reach `adapters/aws/step_functions.rs`. It
assumes that role, checks the description, and reads one reverse-ordered page
without execution data. `classify_refusal` reads the type of a refused read and drops its text.
Only the typed projection reaches the command. By default each
decision is audited with a caller UID and request ID. No raw ARN is logged.

To reproduce a trace without AWS, run
`cargo test --features test-fakes --test scenarios -- agent_policy_traces`.
The scenario checks the two signed reads after role assumption, then matches
each result to its own allowed audit entry using the generated request ID.
It covers both a linked state and an incomplete history.

Files: `cargo xtask map agent-policy` and `cargo xtask map audit`.
