# Coding agents

[Guide](README.md) · [日本語](agents.ja.md)

Ask your agent **“Which GitHub account am I using?”** With the `github` API
configured, it can check the request first and then return just the login.

```sh
kurama api github /user --dry-run --json
kurama api github /user --jq .login
```

- **`kurama api` authenticates the request.** The agent can call the API without putting the token in its prompt. A response can still contain sensitive data. Select the fields you need with `--jq` and review the result before sharing it.
- **`kurama exec` passes credentials to a process.** The command and its children can read them. Use a trusted program and a narrowly scoped role. The parent shell stays unchanged.

For unattended runs, see [agent policy](#guardrails-for-agents-agent),
[audit logs](#audit-log-kurama-audit), and the [MCP server](mcp.md).

## Command discovery, Claude Code skills, and error handling

| An agent needs | kurama gives it |
| --- | --- |
| To learn the commands before running one | `kurama agent` prints a short first page for the installed version: the rules, an example of each task, and the list of its chapters. `kurama agent <TOPIC>` prints one, and `kurama agent --json` a catalog of every command. |
| To learn an API before calling it | `kurama api <API> --schema` prints one JSON contract covering every operation. `--skill` turns it into an Agent Skill (`SKILL.md`). |
| To know what a call will do | `--dry-run --json` prints a request summary and each effect the run would have: an API request, a 1Password read, an STS call, a browser launch. |
| To recover from a failure | With `--json` or `--jq`, a failure is one JSON document on stderr with `code`, `category`, `exit_code`, `message`, `hint`, `retry` and `next_actions`. |
| To know when to stop and ask | Exit code 3 means a person has to act (approve a login, paste a key, unlock 1Password), and the error names the command to give them. Without a terminal, nothing ever waits on a prompt. |
| To run unattended | A 1Password service account token, read from the keychain, supplies MFA codes and secrets without a prompt. One cached MFA session serves every role behind it. |

Give your agent the contract once:

```bash
kurama agent install   # ~/.claude/skills/kurama/SKILL.md, and one Skill per API
                       # generated from its description (kurama-api-<name>/SKILL.md)
```

Enter on the `claude-code` row of the home screen adds the same, with an API's Skill where
kurama has its description already.

Then ask it in plain words, such as "list my open GitHub issues" or "how many
rows are in last month's orders on S3", and it runs kurama:

```bash
kurama api github issues/list-for-authenticated-user -P state=open --jq '.[].title'
kurama data 's3://my-bucket/orders/2026-08.parquet' --aws-profile ops --query 'SELECT count(*) FROM data' --json
```

## Guardrails for agents (`[agent]`)

Every command that Claude Code or Codex runs is an agent run, without any setup:
kurama knows it by the variable each of them sets on its commands
(`CLAUDE_CODE_CHILD_SESSION`, since Claude Code 2.1.172, and `CODEX_THREAD_ID`).
For another agent, set `KURAMA_AGENT=1` in its own settings; so too for an MCP
server that runs kurama, unless it is `kurama mcp`. Any value that is not empty marks
the run, `0` too, and none makes the command of an agent a person's.

An agent run is held to the `[agent]` policy; a person's run never is. For a call that
the policy does not allow, macOS asks the person at this Mac.

### What you are asked

The dialog of macOS takes Touch ID or your login password, and comes before any
credential is read. It says what kurama would do, then where, then what the agent wrote:

```text
kurama is trying to let an agent send POST to https://api.github.com

API: github
Credential: token of github
Path: /repos/acme/shop/issues/12/comments
Body: {"body":"Fixed in 1.4."}
```

- One yes is for one call, and nothing is stored. A request that changes after it, such
  as an operation that moved or a page on another path, is asked again.
- `API` is the section and `Credential` whose token or AWS profile (`AWS profile prod`)
  goes with the request. Two sections can have one host.
- Read it before you agree: the agent wrote or chose everything after the first line. A line
  break, a character that does not print and the spaces of a long run are shown as `\n`,
  `\u{202e}` and `\u{20}`, so they cannot pass for a line of kurama's.
- macOS shows 512 characters. Where a call has more, you see the beginning of its query,
  parameters, headers, body, command or statements and how much is missing:
  `... and 1200 more characters`. With a long path that count can be all there is of an API
  call. Say no if that is not enough, and have the agent show you the rest.
- The method, the host, the path and whose credential it is are never cut. Of a
  statement and a command you see 60 characters or more. A call without room for that is
  refused and nobody is asked: you run the command.
- The value of a header that carries a credential is shown as `****`. For `exec` you see
  the file that runs, whatever `PATH` the agent set. What a script says, in a file or on
  stdin, is not shown.
- `error[AGENT_POLICY_DENIED]` (exit code 3) is the end of the call when you say no, when
  60 seconds pass without an answer, and when nobody can be asked: the screen is locked or
  another user has it, the agent runs over SSH, the Mac has no login password, or it is
  Linux. The message says which it was. Nothing was sent.
- A call through `kurama mcp` asks nobody and is refused.
- `kurama config` asks too, before it saves, when an agent changes the rules for agents:
  `[agent]`, an `[api.<name>]` that has rules of its own, `allow_write = true` of a
  database, what is logged (`[audit]`), what `kurama mcp` offers (`[mcp]`), which notes
  it reads (`[obsidian]`) and which AI or command gets your questions (`[tui] ask`). The
  dialog has a line for each key that changes, such as
  `+agent.allow_methods = ["GET","POST"]`. A change that does not fit is refused and nobody
  is asked: the agent changes fewer keys at once, or you run the command. A `--dry-run`
  says whether you would be asked.

It keeps an agent from answering for you. It does not stop a program that sets out to get
around kurama: that runs as you, so it can remove the variable that marks its run, edit
config.toml by hand, name another file with other rules (`KURAMA_CONFIG_PATH`, `HOME`,
`XDG_CONFIG_HOME`), or read a credential without kurama. The rules of
`[api.<name>.agent]` hold for that section: an agent can add another one for the same
service, give one without rules another `auth`, or change what an `[auth.*]` reads, and
nobody is asked. What has to hold for every API belongs in `[agent]`. For a profile whose
role the AWS SDK gets itself (IAM Identity Center, `web_identity_token_file`,
`credential_source`, a role that only `~/.aws/credentials` names), the SDK reads `~/.aws/config` once more after your answer. **What makes something impossible
is a token or a role without the permission for it.** `kurama exec`, `env` and `token` with
an `[auth.*]` source hand the agent a token, and nobody is asked.

An `operationId` says neither its method nor its path, so kurama looks it up in
the API description. Where fetching that takes the API's credential
(`openapi_auth`), the cached copy decides before the fetch, however old it is.
An operation the copy does not have ends with `error[API_SPEC_UNAVAILABLE]`
(exit code 1), and one that has changed since may be refused at its old path, or for a
parameter that is new. For these, run `kurama api <API> --ops --refresh-spec`, which
fetches the description with that credential, lists the operations and is open to an
agent, then try again. Where only the parameters have changed, `--refresh-spec` on the
call itself is enough: you are asked, and the new description checks them. A target given
as `METHOD /path/{param}` needs no lookup. For an operation
that has moved to a denied method or path you are asked after the description was
fetched again, and nothing is sent before your answer.

An agent run is also non-interactive, whatever its streams are. This matters
for an agent whose harness gives it a pseudo terminal: no TUI opens, stdout
gets the same bytes a pipe would, progress never rewrites a line, and no MFA
code is asked for. OAuth logins and 1Password prompts are not affected.

```toml
[agent]
allow_methods = ["GET", "HEAD"]  # the default: what `kurama api` may send
allow_paths = []                 # empty: every path; `*` is any run of characters
deny_paths = ["/admin*"]         # matched against the URL path, never the query
exec_readonly = true             # the default: `exec` and `env` of an AWS profile attach ReadOnlyAccess, `console` asks

[api.github]
base_url = "https://api.github.com"

[api.github.agent]               # each key named replaces the [agent] one for this API
allow_methods = ["GET", "POST"]
```

Every GraphQL call is a POST, a query too. For an API such as `linear`, set
`allow_methods = ["GET", "POST"]` in `[api.linear.agent]`, which allows its mutations as
well.

A path is held to the rules as it is sent and as a server may read it, decoded
and without `//` and `;x`: `deny_paths` refuses either reading, and
`allow_paths` needs both. An encoded `..` is refused under either rule. kurama cannot know every way a server routes, so
prefer `allow_paths` to `deny_paths`, and give an agent a token that cannot do
what you deny. The method a header names in place of the request's
(`X-HTTP-Method-Override` and its like) is held to `allow_methods` too; one that a
query or a body names (`_method=DELETE`) is not seen.

In an agent run, `db --execute --commit` asks you, and only where the section has
`allow_write = true`. `--rollback` and every `--dry-run` ask nothing. To try your
rules, run `kurama api <API> <TARGET> --dry-run` yourself: it says whether an
agent's run may send the request, asks you or is refused, and which rule
decides. With
`exec_readonly`, `exec` and `env` of an AWS profile get the role with
ReadOnlyAccess. `--full-access` asks you for the role's own permissions; in a person's
run it changes nothing. `console` asks you too, as the agent may reach the browser that is
signed in; `console --readonly` asks nobody. An IAM user, a
profile of IAM Identity Center, as the home screen makes them, and a profile with a
source of its own have no role session kurama could attach ReadOnlyAccess to, so there
both ask you for all their permissions. A yes to `exec` is for the command that was
shown and whatever it starts, and `env` gives the agent the credentials until they
expire. A
`credential_process = kurama env <profile> --json` in `~/.aws/config` is held to
this when an agent runs the tool: with `--full-access` in that line you are asked each
time the tool needs credentials.

## Audit log (`kurama audit`)

<p align="center">
  <img src="../assets/kurama-audit.webp" alt="kurama audit --watch: seven calls of an agent, newest first, with the time, command, target, request, status and duration of each; a POST and a DELETE to GitHub are marked refused" width="100%">
</p>

A live `diagnose` records the UID, decision and request ID by default,
including local CLI calls. Match the result's `request_id` with that field
in `kurama audit --json`. The execution name, state and event data are omitted.

Each `tools/call` that `kurama mcp` answers adds an `mcp` entry by default, over
stdio and HTTP alike. It records the known tool in `target` (or `unknown`), the
`client` when `[mcp.clients]` names one, and the `decision`:

- `allow`: the command starts and does its own checks, so it can still refuse
  the request. How it ended is in its own entry, which has the same `call_id`.
  `ready` and `list_apis` have no such entry, nor has a command that finds the
  configuration invalid.
- `deny`: the server refused the call and ran nothing.
- `interrupted`: a second entry for an allowed call whose command did not end:
  `[mcp] call_timeout` came, the client or the server went away, or the command
  could not be started.

The server makes the `call_id`; one that a client sends is ignored. An `mcp`
entry has no exit code.

By default, each `api`, `exec`, `env`, `console`, `token`, `db`, `data`, `s3` and `obsidian`
call of an agent run is appended to `~/.local/state/kurama/audit.jsonl` (mode 600), and
each `kurama config` command that asks you about its rules. `[audit] enabled`
changes that, as shown below. An entry records:

- the time, the command, and the API, source, database, workspace or S3 connection
  (`ad-hoc` for `s3 --aws-profile`, and for what an agent named that is no section of
  the configuration), or for `config` the sections you were asked about;
- the HTTP method and, for an OpenAPI operation, the unexpanded route template in `route`;
- the status, the exit code and the duration;
- whether an agent ran it, and what the person who was asked answered: `yes`, `no`,
  `timeout`, or why nobody could be asked (never the question);
- `exec`'s program (never its arguments);
- the SHA-256 of the SQL for `db` and `data`.

Plain requests omit the path.
The activity monitor can copy a static route, but leaves a request with no
route or missing parameters off the clipboard.

No secret, header or body is written. `kurama audit [--since 12h] [--json]`
lists the log. If the log cannot be written, kurama prints one warning; the
call itself does not fail.

`kurama audit --watch` shows the calls while an agent works, newest first. `/`
keeps the ones that have every word you type, also as a part of a longer one: who
(`agent`, `person`), an MCP client, a command, a target, a path, or how it ended
(`ok`, `failed`, `refused`, `404`).
Here an agent tried to write, and the `[agent]` policy stopped it:

```text
┏ Calls 1/6  /agent refused ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃   UTC      CMD  TARGET REQUEST              STATUS      TOOK   ┃
┃ ▸ 08:01:01 api  pets   POST /v1/pets        refused     3ms    ┃
```

A call that is missing there may still have been made: the log starts on the day
in the title, since only two files of `max_bytes` are kept, of your own calls only
`diagnose` is in it unless `enabled = true`, and a line that cannot be read is
counted, not shown.

```toml
[audit]
enabled = true         # every run; false: none; absent: agent calls, diagnoses and MCP decisions
max_bytes = 1048576    # the default: past it the log moves to audit.jsonl.1
```

## Diagnose a failed Step Functions execution

Try the offline example first. It skips configuration, credentials, network
access and the audit log. No execution ARN is needed or accepted.

```sh
kurama diagnose --sample
```

Look for `"sample": true`. In `linked`, the event chain identifies the failed
state as `Charge`. In `insufficient_evidence`, the page ends before the state
entry, so the state is null and confidence is unknown. Both `wrong_account`
and `unapproved_caller` return `deny`. The latter checks a different local
UID.

For a real execution of one Standard workflow, run the command with its ARN in a
terminal:

```sh
kurama diagnose arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed --json
```

The first time nothing may be diagnosed. kurama finds your AWS profile with a role in
the ARN's account and region, asks which one where there are several, shows a section
like the one below, with no state in it, and adds it to config.toml once you answer
`y`. It then goes on with the
execution. From then on your agents can diagnose that state machine too. kurama asks
only while there is no section: it never changes one, and an agent's run is refused
without a question.

A state's name is `withheld` until you add it to `states`: name those that are safe to
return. Grant the role `states:DescribeExecution` and `states:GetExecutionHistory`
only on the intended execution ARNs. The optional `[mcp]` example offers just this
tool on stdio. Merge it with your existing tool list if needed. HTTP refuses this
tool. `kurama config add --file FILE` saves sections you write yourself, also beside
an `[agent]` you have; `uid` is what `id -u` prints.

```toml
[agent.step_functions]
uid = 501
profile = "dev"
role_arn = "arn:aws:iam::123456789012:role/Dev"
state_machine_arn = "arn:aws:states:ap-northeast-1:123456789012:stateMachine:Orders"
states = ["Charge"]

[mcp]
tools = ["diagnose_execution"]
```

The profile's role, account, region and machine must match before credentials
are resolved. Without a terminal, and in an agent's run, missing configuration denies
access. A refusal names the key that
does not fit, and `kurama config check` finds it without a run. Nobody is
asked with Touch ID here. The local UID identifies the OS user. Clients
sharing the user share access. Use a trusted launcher and configuration. A
client with shell access as that user can run other commands, including `exec`,
which gives credentials to its child.

A linked failure can report `state: Charge` and event IDs `[6,5,4,3,2]`.
This identifies the state only. Check the linked events before inferring a
cause. Evidence may instead be missing, incomplete, or withheld by the state
allowlist. The diagnostic reads at most 100 recent events, one page, 1 MiB
per reply and 30 seconds overall after authorization. It returns no execution
payload, cause or upstream error text. It does not search Lambda or logs.
A refused read says what to do next: wait (`DIAGNOSIS_THROTTLED`), run it again
(`DIAGNOSIS_SESSION_EXPIRED`) or change the role (`DIAGNOSIS_DENIED`).

The pilot accepts unqualified `arn:aws:states` executions with ASCII letters,
digits, hyphens and underscores in machine and execution names. It follows
simple Task, Lambda and Fail chains. Unsupported chains give no state.
