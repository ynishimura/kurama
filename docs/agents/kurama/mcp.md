## `kurama mcp`

An MCP server on stdio (JSON-RPC, one message per line; protocol versions
2025-06-18, 2025-03-26 and 2024-11-05). Register it with an MCP client as
the command `kurama mcp`. stdout carries the protocol only.

| Tool | Arguments | Runs |
| --- | --- | --- |
| `diagnose_execution` | `arn` | `kurama diagnose ARN --json` (explicit opt-in, stdio only) |
| `ready` | none | `kurama status --ready --json` |
| `list_apis` | none | `kurama status --only api --json` |
| `list_operations` | `api`, `query`? | `kurama api API --ops [QUERY] --json` |
| `describe_operation` | `api`, `operation` | `kurama api API --schema OPERATION` |
| `call_api` | `api`, `target`, `method`?, `params`?, `query`?, `body`?, `shape`?, `sample`? | `kurama api API TARGET --json` (`-P`, `-d`, `--shape`, `--sample`); `query` is appended to TARGET, each value percent-encoded |
| `query_data` | `request`, `workspace`? | `kurama data [WORKSPACE] --request - --json` |
| `query_db` | `database`, `request` | `kurama db DATABASE --request - --json` |
| `obsidian_search` | `query`, `path`?, `limit`? | `kurama obsidian search QUERY --json` |
| `obsidian_read` | `path` | `kurama obsidian read PATH --json` |
| `obsidian_files` | `folder`? | `kurama obsidian files [FOLDER] --json` |

Each call is kurama run again with `KURAMA_AGENT=1`, whatever the server's
own environment says: the `[agent]` policy applies, the audit log records
the call and what the server decided about it, and the result is the fields of that command's JSON the tool is
permitted (below), once as text and once as `structuredContent` when it is
an object. A failure is a tool result with `isError: true` and the
command's error document, `next_actions` included, as
`{"error": {"code", "message", "hint", ...}}`; no other line of stderr is
passed on. A number of a row is a JSON number with every digit, in both. A query cut at `max_rows` or `max_result_bytes` answers the rows
it had, `truncated: true`, and that `error` beside them. Nothing waits for
a person, because the call has no terminal. MCP offers no `--confirm`:
a call the policy refuses is made by a person on the command line.
`query_data` refuses `args.export` and `query_db` the `execute` operation
before anything runs. A call ends after `[mcp] call_timeout` seconds (600 by
default). `[mcp] tools` names the tools offered; a tool it leaves out is
absent from `tools/list`, and a call of it is a refused tool result. The
`obsidian_*` tools are offered only when `[obsidian]` is configured (see
`kurama obsidian`), and naming one in `tools` without it is `CONFIG_INVALID`. The
configuration is read at start, so an invalid one stops `kurama mcp` with
`CONFIG_INVALID` before it answers anything.

`[mcp] apis`, `databases` and `workspaces` name the `[api.*]`, `[db.*]` and
`[data.*]` sections the tools reach; a name no section has is
`CONFIG_INVALID`. Once a list is written, `list_apis` and `ready` list its
sections only, and a call that names another one is a refused tool result
(`... is not one [mcp] apis names`), the same whether or not that section
exists. With `apis`, a description file named by its path is refused, and with
`databases` a SQLite file; with
`workspaces`, `query_data` needs `workspace` and takes only the `args` that
say what to read and how much (`table`, `columns`, `sql`, `explain`,
`max_rows`, `max_result_bytes`, `query_timeout_secs`): another input
(`from`), an AWS profile, an S3 connection or region, reader options and
the engine's bounds are the workspace's own. With any list written, `ready`
leaves out the AWS profiles and `[auth.*]` sources, which no tool names.
`apis` separates sections, not URLs: `call_api` still takes a URL on the
API's own origin, with that API's credential, so two sections on one origin
are told apart by `[api.<name>.agent] allow_paths`.

Whatever the lists say, a query request names its `args` (an object, not a
list of positions) and sends its statement as `args.sql`: `args.file`, a
local file read as the statement, is not offered over MCP.

`max_rows` and `max_result_bytes` hold the rows of a `query` or a `preview`
whatever the request asks: a larger limit in the request is lowered before
the command runs, and a request that names none runs under its section's
limits and is cut on the way out. Rows that were cut are a tool result
with `isError: true`, the rows that fit, `truncated: true`, `stop_reason`
and an `error` (the command's own, or one that names the `[mcp]` limit);
only a preview that stopped at `max_rows` is a full window, `truncated:
true` and no error. The other operations -- `tables`, `schemas`,
`describe`, and `summary`, which is one row of statistics per column --
run under the request's and the section's own limits and are not held to
`[mcp]`'s: a `query_db` listing pages with `args.limit` and
`meta.next_cursor`. An answer of any other tool over
`max_result_bytes` is a refused tool result saying so.

| Tool | What its answer holds |
| --- | --- |
| `ready` | `schema_version`, `kind`, `ready` (of the rows listed), `hint` (what to do first, where nothing is configured), `sources[]`: `name`, `kind`, `state`, `reason`, `expires_at`, `next_actions` |
| `list_apis` | per API: `name`, `kind`, `base_url`, `description`, `auth`, `auth_status`, `aws_profile` |
| `list_operations` | the operations, as the description has them |
| `describe_operation` | `schema_version`, `api` (`name`, `base_url`), `description` (`title`, `version`, `description`, `server`, and of `source`: `kind`, `fetched_at`), `options`, `operations`, `warnings` |
| `call_api` | `status`, `body`, and `headers` without those that carry a credential (`set-cookie`, `authorization`, `x-api-key`, ...) |
| `query_db`, `query_data` | `schema_version`, `kind`, `operation`, `target`, `columns`, `rows`, `row_count`, `truncated`, `stop_reason`, `result_bytes`, `elapsed_ms`, `parquet`, `engine`, and of `meta`: `limits`, `engine`, `transaction`, `consistency`, `observed_at`, `returned_rows`, `returned_result_bytes`, `next_cursor`, `next_actions`, `region`, `region_source`, `bytes_transferred`, `request_count`, `input_count`, `input_bytes`, `inputs_omitted`, `sources[]` (`name`, `format`), `inputs[]` (`source`, `size`, `modified`) |
| `obsidian_*` | the command's answer, already held to `allow_paths` |

What is left out stays on the machine: the file, host, tunnel and AWS
profile a query went through, the path or URL a description was read from,
and anything a later
version adds to a command's JSON until it is listed here. An error's
`message` and `hint` are kurama's own text, passed on as written: they can
name a configuration file, an input path or a host the command could not
reach. Where the hint of `call_api` names `kurama api API --ops --refresh-spec`,
call `list_operations`, which fetches the description then. A `call_api` that the API answered outside 2xx holds the response
(`status`, `headers`, `body`) and the `error` beside it. The command line
prints its own JSON unchanged.

### Over HTTP: `kurama mcp --listen`

For a client that runs in the cloud and cannot start a local process
(ElevenLabs Agents, the xAI, Claude or OpenAI APIs, a claude.ai custom
connector), `--listen` serves MCP Streamable HTTP on `[mcp] listen`: JSON
responses only, no session, no SSE stream. Use a TLS reverse proxy that
sets the upstream `Host` to the loopback listener, for example
`127.0.0.1:8807`. Preserve `Authorization` and `Origin`. A public Host
forwarded unchanged is answered with 403.

```toml
[mcp]
listen = "127.0.0.1:8807"                         # loopback only
token = "op://Agent/kurama-mcp-token/credential"  # a reference, never the value
tools = ["list_operations", "describe_operation", "call_api"]
apis = ["example"]                                # the [api.*] those tools reach
call_timeout = 25                                 # below the client's own timeout
max_concurrent_calls = 2

[api.example]
base_url = "https://api.example.com"
```

Every request carries the token in `Authorization`, as `Bearer <token>` or
the token alone. The token is checked first, so a request without it is
`401` whatever its path or method; a request with any `Origin` header or without exactly one
loopback `Host` receives `403`, a path other than `/mcp` `404`, a method other than POST `405`, a
`Content-Type` other than `application/json` `415`, an `MCP-Protocol-Version`
this server does not speak `400` (except on `initialize`, which negotiates
the version in its body), a body over 1 MiB `413`, and a body not received
within 30 seconds or one that is not one JSON-RPC message `400`; a
connection that has not sent its headers within 10 seconds is closed. A request is answered `200` with one JSON
response, a notification or a response `202`. The token is read once at
start: changing it takes a restart, and an empty value is
`SECRET_INVALID`. stderr gets `listening on ADDRESS`, then
one status line labeled `POST /mcp` or `other request`. HTTP requires
`listen`, either `token` or named clients, a nonempty `tools` list and, for each offered tool that
names a section, its list (`apis`, `databases`, `workspaces`; an empty list
offers the tool and reaches nothing); a kind without a list is not listed
by `ready` either. Missing settings, a non-loopback
address, a literal token or an unknown tool result in `CONFIG_INVALID`; a port another process holds is
`MCP_LISTEN_FAILED` (exit 1).

For separate client permissions, replace the shared token with
`[mcp.clients.NAME]` sections. Each needs its own secret reference in `token`
and a nonempty `tools` list. Give it only the `apis`, `databases` and
`workspaces` it may use. Omitted lists are empty. The server rejects grants
outside the listener's lists and two references resolving to the same token.
Limits and API method and path rules remain shared. Only the bearer selects
the client. An admitted HTTP request logs the configured name. Its HTTP
status alone does not tell you whether a tool was allowed.
`kurama audit --json` has an `mcp` entry for each call, on both transports,
unless auditing is off: `target` is the tool, `client` the configured name when
there is one, and `decision` is `allow`, `deny`, or `interrupted` for a second
entry when the command of an allowed call did not end. An `allow` applies only
to dispatch. The command applies its own policy and logs separately, with the
same `call_id`. The server makes that id and ignores one a client sends.
Stdio uses the global lists without client authentication.

### Listener review (#139)

**Confirmed.** Stdio opens no socket and inherits the local process's
authority. HTTP requires an explicit loopback listener and one matching
authorization value. Host accepts IPv4 loopback addresses, `[::1]` and
`localhost` with an optional port. Browser origins and preflight requests
receive no CORS grant. Tool and section allowlists apply before execution.
See `mcp_http_checks_the_listener_boundary_before_running_a_tool`,
`mcp_http_holds_a_client_to_the_listed_sections` and
`mcp_tool_results_follow_the_output_policy`.

**Not applicable.** The OAuth login callback binds separately to IPv4
loopback for one flow, checks state and has no MCP tools. Keep it out of
the reverse proxy.

**Needs follow-up.** A shared bearer identifies one trust group. Use
independent tokens under `[mcp.clients.NAME]` to separate clients. Single-use
approvals and finer client permissions remain in #58.
Restrict access
to the secret store and configuration. Tokens have no automatic expiry.
Stop the listener to revoke access, rotate the secret and restart. Check
proxy forwarding and token rotation on upgrades. Remote OAuth is #61.

Use [short-lived roles with minimum permissions](https://docs.aws.amazon.com/IAM/latest/UserGuide/best-practices.html).
Review [CloudTrail events](https://docs.aws.amazon.com/awscloudtrail/latest/userguide/cloudtrail-user-guide.html)
for unexpected role use. Configure [AWS cost alerts](https://docs.aws.amazon.com/cost-management/latest/userguide/manage-ad.html)
and usage alerts at the model provider.

### Failed Standard executions

`kurama diagnose ARN --json` and `diagnose_execution` use the local process
UID and the one role and machine in `[agent.step_functions]`. Only the ARN
is accepted. The tool must be named in `[mcp] tools` and is unavailable to
`--listen`. All clients running as the same OS user share that authority.
A denied request ends with `AGENT_POLICY_DENIED` before credential access. The
message says whether the section is missing, which key does not fit, or that the
ARN is of another state machine.
There is no confirmation override. No failure holds text that AWS or a
`credential_process` wrote:

| Code | Do this |
| --- | --- |
| `DIAGNOSIS_THROTTLED` | wait a minute, then call once more |
| `DIAGNOSIS_SESSION_EXPIRED` | call once more: every call asks for its own session |
| `MFA_TOKEN_UNAVAILABLE`, `MFA_PROVIDER_FAILED` | ask a person for an MFA code or a 1Password sign-in, as the hint says |
| `DIAGNOSIS_DENIED` | stop, and give the person the permissions the hint names |
| `STS_*`, `AWS_CREDENTIALS_MISSING`, `SECRET_UNAVAILABLE` | the role gave no session; ask a person to run the command in the hint, which shows why |
| `DIAGNOSIS_FAILED` | check the ARN and that the execution failed; it could not be verified |

For a synthetic `arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed`,
a linked `Charge` task can give `event_ids` of `[6,5,4,3,2]` and
`confidence` of `state_only`. The state does not prove a root cause.
Follow `next_check`. Never infer a state from missing, incomplete or
withheld evidence. No automatic log or Lambda lookups follow.
