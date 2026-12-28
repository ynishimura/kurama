## Commands

| Command | stdout | When |
| --- | --- | --- |
| `kurama diagnose --sample` | Synthetic JSON with `sample: true` | Try a linked failure, incomplete evidence and two refusals offline. Never use the sample as evidence for an incident. |
| `kurama diagnose ARN --json` | Account, region, machine, status, evidence, confidence, state, event IDs, next check and request ID | Investigate one failed Standard execution allowed by `[agent.step_functions]`. Match `request_id` in the audit log when enabled. |
| `kurama status --json` | JSON array | Find names and whether a person must act first |
| `kurama agent install [--dir DIR] [--offline] [--dry-run] --json` | `{dir, dry_run, skills: [{skill, api, path, status, reason}]}`; `status` is `written`, `unchanged` or `skipped` | Install kurama's Agent Skill and one per `[api.*]` with a description (`kurama-api-<name>/SKILL.md`) under `~/.claude/skills`; a file is written only when it differs, nothing else is touched, and `--dry-run` reads descriptions from the cache only and writes nothing |
| `kurama status --ready --json` | `{ready, sources: [{name, kind, state, reason, expires_at, next_actions}]}`; with nothing configured `ready` is false and `hint` says what to do first | Before a run: which sources work now, and the command a person runs for the rest |
| `kurama config check --json` | one report with the file in use, each `openapi` and diagnostics | After editing config.toml: every problem at once, without a secret store, a keychain or the network |
| `kurama config add --file - [--dry-run] --json` | `{path, changed, applied, changes, warnings}` | Add new `[auth.*]` / `[api.*]` / ... sections, checked whole before the file is written |
| `kurama config set PATH VALUE --json` / `config set --file - --json` / `config unset KEY... --json` / `config remove SECTION... --json` (each with `--dry-run`) | `{path, changed, applied, changes, warnings}` | Change a key, replace whole sections, remove keys or sections in place; the result is checked whole first |
| `kurama config show [PATH] --json` / `config list [SECTION] --json` / `config path --json` | the saved values (literal secrets redacted), the sections and keys, the file in use | See what config.toml holds without resolving anything |
| `kurama preset --json` | the bundled provider presets: `[{id, title, auth, api, inputs, setup}]`; reads no configuration |
| `kurama preset setup <ID> --set k=v... [--as NAME] [--auth-as NAME] [--dry-run \| --offline] --json` | `{kind: "preset_setup", preset, api, auth, path, dry_run, complete, steps: [{step, state, detail, next}], toml, changes, warnings}`; see `kurama agent setup` |
| `kurama exec <profile> [--env-var NAME] -- <cmd>...` | the command's output | Run tools with the credentials or the token in their environment. The token of an `[auth.*]` source is in its `env_var` (`kurama status --json` names it), or in NAME, where the command reads it from a variable of its own |
| `kurama env <aws-profile> --json` | credential_process JSON; an `[auth.*]` source is `KIND_UNSUPPORTED` (use `token --json`) | A program needs AWS credentials as JSON |
| `kurama unset` | `unset` lines for every variable `env` exports | Clear the credentials from a shell you exported them into |
| `kurama api <API> <TARGET> [--json] [--jq F] [--include]` | response body, jq results, or `{status, headers, body}` | Call an API with the source's bearer token or a SigV4 signature |
| `kurama api <API> --ops [QUERY] --json` | JSON array of operations | Find an operation in the API's OpenAPI description |
| `kurama api <API> <OP> --describe --json` | parameters, request/response shapes, scopes, example command | Learn what an operation takes before calling it |
| `kurama api <API> [OP] --schema` | one versioned JSON contract: options, full parameter/body schemas, limitations | Build calls to an API from its description without calling it |
| `kurama api ./openapi.yaml --ops\|--schema`, `kurama api ./openapi.yaml <OP> --describe` | the same documents | Read a description file no `[api.*]` section names; an agent's run sends nothing to it |
| `kurama api <API> --skill` | a `SKILL.md` (Agent Skill) for the API, written from the `--schema` contract | Install an API-specific Skill for an agent |
| `kurama api <API> <OP> -P name=value ... [-d BODY]` | the same | Call an operation of the description; kurama places the parameters |
| `kurama data [WORKSPACE_OR_INPUT]... --query SQL --json` | one bounded result | Analyze a workspace, or join local/S3 CSV, JSONL and Parquet files and local SQLite files |
| `kurama agent data --json` | capability and request schemas | Discover the data CLI without configuration or service calls |
| `kurama db <DATABASE> --tables --json` | one bounded result | See what a configured database or a SQLite file holds |
| `kurama db <DATABASE> --query SQL --json` | one bounded result | Run one read-only statement against it |
| `kurama agent db --json` | capability and request schemas | Discover the database CLI without configuration or a connection |
| `kurama agent s3 --json` | operations, their flags and default bounds | Discover the S3 CLI without configuration or a request |
| `kurama s3 <S3> [TARGET] --list --json` | one bounded listing with `complete` and a `cursor` | See the prefixes and keys under an S3 prefix |
| `kurama s3 <S3> [TARGET] --search TEXT --json` | the matching keys, `scanned_objects`, `complete` | Find keys by a literal substring |
| `kurama s3 <S3> s3://bucket/key --head --json` | size, type, ETag, storage class | See one object's metadata |
| `kurama s3 <S3> s3://bucket/key --preview --json` | at most `--bytes` of it, `next_offset`, `complete` | Read the start (or the next range) of an object |
| `kurama s3 <S3> [TARGET] --search-content TEXT --json` | matching lines, `skipped`, `complete` | Find text inside the objects under a prefix |
| `kurama token <source> [--json]` | the access token | A tool needs the bearer token itself |
| `kurama token <source> --fingerprint [--json]` | `sha256:<hex>` of the token, or `{fingerprint}` | Check that two sources, or a source before and after a change, hold the same value without printing it |
| `kurama login <profile> [--force]` | nothing | Cache an MFA session or store a token before unattended work; `--force` replaces one that is still valid. For a `keychain://` reference it asks the person at the terminal for the key first and keeps it (exit 3 without one). Where nothing is kept (Linux without `KURAMA_SESSION_STORE`) it still exits 0 and stderr says that the login lasts for this command only, and why; a store that was asked for and fails is exit 3 |
| `kurama logout <profile>` or `--all` | nothing | Drop cached MFA sessions and stored tokens. For a profile of IAM Identity Center it ends the login of every profile that uses it, and the AWS CLI's: a person has to sign in again. `--all` leaves that login. `--all` takes the names of `~/.aws` and config.toml; `logout <source>` also reaches the token of a source whose section is gone; stderr says `Nothing was cleared` where none are kept. The key a person pasted goes with `logout <source>` only, which is the person's to run (`AGENT_POLICY_DENIED` in yours); `--all` leaves it and names it |
| `kurama agent [TOPIC]` | the first page of this guide, or one chapter; `all` prints every page | Before the first use of kurama, or when a command's behavior is unclear |
| `kurama agent --skill` | the Agent Skill that points at this guide | Install it by hand; `kurama agent install` writes it |
| `kurama agent --json` | one JSON catalog of every subcommand | Build a command line from the binary's own definition instead of from this guide |
| `kurama audit [--since 1h] --json` | `{entries: [{time, command, target, agent, method, route, status, program, sql_sha256, exit_code, error_code, duration_ms, approval, decision, client, call_id}], unreadable_lines}` | See the `api`, `exec`, `env`, `console`, `token`, `db`, `data`, `s3` and `obsidian` calls and the `config` changes of the rules that the audit log recorded, and what `kurama mcp` decided about its calls: an agent's run by default, every run's with `[audit] enabled = true`. `approval` is what the person at the Mac answered (`yes`, `no`, `timeout`, or why nobody could be asked). `unreadable_lines` counts lines of the whole log, also with `--since` |
| `kurama mcp [--listen]` | JSON-RPC on stdout, one message per line; with `--listen`, MCP Streamable HTTP on `[mcp] listen` and nothing on stdout | Register kurama as an MCP server: its tools run `api`, `data`, `db`, `status` and `status --ready` as an agent (`kurama agent mcp`) |

`kurama agent --json` is read off the binary's argument definition, so it
cannot drift from what the parser accepts. Like the rest of `agent` it reads
no configuration and calls nothing. It is one line of JSON:
`schema_version` (1; bumped when a field is removed or renamed), `binary`
(`name`, `version`), `commands` (keyed by subcommand name in `--help` order,
each with `about`, `json_errors` -- whether a failure with `--json` or `--jq`
is one JSON error document on stderr -- `usage_error` -- `{code,
without_json}` when kurama reports a bad argument itself, null when clap's
text with no `error[CODE]` line is all it prints -- `request_contract` --
whether `kurama agent <name> --json` describes its request -- `arguments`,
`groups` and nested `subcommands`) and `exit_codes` (each `exit` with its `meaning`
and every `error[CODE]` that ends with it). An argument carries `id`,
`positional`, `long`, `short`, `value_name`, `takes_value`,
`value_optional` (the value may be left out, as in `api --ops [QUERY]`),
`required`, `multiple`, `values` (the accepted values when they are a fixed
list), `default`, `value_hint`, `completer` (kurama completes its value),
`help`, `conflicts_with`, `requires` and
`required_unless_present`, all naming other arguments by `id`; a group
without `multiple` takes at most one of its `args`. The same binary prints
the same bytes every time. `--jq` takes a part of it:
`kurama agent --jq '.commands.api.arguments[].long'`.

Prefer `exec` and `api`. The credentials go only into the command's
environment or the request; `env --json` (AWS) and `token` print them on
stdout, so use those two only to feed a program. `status --json`, `token --fingerprint` and `api ...
--dry-run` check a source without printing a secret, and a printed token never
goes into a report, a log or a message.
Add `-r` / `--readonly` to `exec` or `env` on an AWS profile to attach the
`ReadOnlyAccess` policy. `exec` replaces kurama with the command, so its exit
code is the command's.

An SSO profile (`"auth":"sso"` in `status --json`) gets its role from IAM
Identity Center with a login only a person can give: `kurama login <profile>`
in a terminal opens the browser for it (`aws sso login` gives the same one).
Without one your run is `AWS_CREDENTIALS_MISSING` (exit code 3) with that
command as its hint. The same error without a command names the setting of
`~/.aws` a person corrects.

Any other profile without `role_arn` is an IAM user (`"auth":"iam_user"` in
`status --json`): `exec` / `env` (in your run only when the person agrees
with Touch ID, see `kurama agent rules`) hand out the keys it signs with (its
`[onepassword]` / `[onepassword.mappings]` item, else its own entry in the
shared credentials file) with no session token, or, with `mfa_serial`, the
MFA session GetSessionToken gives them, cached like any other MFA session
(`kurama login` gets it up front). Nothing narrows an IAM user's keys, so
`--readonly` on it is `PROFILE_INVALID` and `console` is `KIND_UNSUPPORTED`,
both before any credential is read. `--readonly` is `PROFILE_INVALID` too on an
SSO profile, on a role with a `web_identity_token_file` or a `credential_source`, and
on one that only `~/.aws/credentials` names: the AWS SDK
assumes it, for an hour and without a session policy.

The home screen and API explorer also require `TERM` other than `dumb`;
otherwise they exit 2 with a hint. `status`, `api --ops`, `--describe`, `--schema`, `--skill` and
explicit API targets work without the TUI. A nonempty `NO_COLOR` disables
TUI colors while retaining selection and badge emphasis.

