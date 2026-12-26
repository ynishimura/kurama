# Commands

[Guide](README.md) · [日本語](usage.ja.md)

The commands for the shell, AWS, APIs and the configuration, by example. For the others
see [Files and S3](data.md), [Databases](databases.md), [Coding agents](agents.md)
(`audit`, `diagnose`) and [MCP server](mcp.md).

```bash
kurama                       # TUI: pick a profile (needs a terminal)

kurama env dev               # assume the role and export the credentials into this shell
kurama env prod --readonly   # attach the ReadOnlyAccess policy to the session
kurama env dev --json        # credential_process JSON on stdout, no shell changes
kurama exec dev -- aws s3 ls  # run one command with the credentials; this shell is unchanged
kurama console prod          # assume the role and open the AWS console
kurama console prod --no-browser   # print the sign-in URL on stdout instead, for a browser on another machine

kurama login ops             # get and cache an MFA session now (no-op while one is valid)
kurama login ops --force     # replace the cached session
kurama login corp            # SSO profile: sign in to IAM Identity Center now (no-op while the login is valid)
kurama status                # profiles, sources and APIs with their state; * marks what this shell holds
kurama status --json         # the same as one JSON array
kurama config check          # every problem in config.toml at once; no secret store, keychain or network
kurama config show auth.github   # the saved values, literal secrets redacted (list, path: sections, the file)
kurama config add --file new.toml   # append sections, checked whole first; --dry-run writes nothing
kurama config set core.log_level debug       # change one key in place; set --file replaces whole sections
kurama config remove api.old   # remove sections (unset removes keys); an [auth.*] an API still uses is refused
kurama preset                # the bundled provider presets (GitHub, Google, Linear, ElevenLabs, OpenAI, Slack, Contentful, Fireworks, Jira, Zendesk, Backlog); reads no configuration
kurama preset setup github --dry-run  # its TOML, checked with the file; nothing written or sent
kurama preset setup github   # asks for the token, tries and keeps it; add (or keep), check, Claude Code Skill, first read; resumable
kurama preset setup github --set secret=op://Agent/kurama-github/credential  # with a token 1Password has: nothing is asked
kurama logout ops            # remove the cached MFA session of the profile's MFA device
kurama logout --all          # remove the MFA session of every profile and the token of every source

kurama login github          # OAuth source: run the grant and store the token (no-op while valid)
kurama login github --no-browser   # print the authorization URL instead of opening the browser
kurama token github          # print the access token (refreshed when needed)
kurama token github --fingerprint   # sha256:<hex> of the token: same value or not, without printing it
kurama api github /user --jq .login          # one request with the bearer token
kurama api github "POST /repos/o/r/issues" -d '{"title":"x"}' --json
kurama api apigw-dev /items                  # SigV4-signed with the aws_profile's role credentials
kurama api github            # the OpenAPI explorer (needs openapi under [api.github])
kurama api ./openapi.yaml    # the same for a description file, without a section or a credential
kurama api github --ops issues               # operations of the description matching "issues"
kurama api github issues/create --describe   # parameters, request/response shapes, scopes, example command
kurama api github issues/create --schema     # the JSON contract an agent builds calls from
kurama api github --skill                    # an Agent Skill (SKILL.md) for the API
kurama api github issues/create -P owner=o -P repo=r -d '{"title":"x"}'
kurama api github --refresh-spec             # fetch the description again
kurama env github            # export the token into its env_var (GITHUB_TOKEN)
kurama exec github -- gh api /user
kurama exec github --env-var GH_TOKEN -- gh api /user   # under the name the command reads

kurama unset                 # remove the variables kurama exported from this shell

kurama agent                 # the first page for agents and scripts: rules, examples, the topics
kurama agent setup           # one topic; `all` prints every page
kurama agent --skill         # an Agent Skill that tells an agent to read it first
kurama agent install         # write it and one Skill per API under ~/.claude/skills
kurama agent --json          # every subcommand, argument and exit code as one JSON catalog
```

For agents and scripts, the [automation guide](../agents/kurama/start.md)
starts with one page that has an example of each task. The chapters behind it
cover the commands, JSON fields, exit codes and how to add an `[auth.*]` source
or an `[api.*]` profile. `kurama agent` prints the guide from the installed
binary, so an agent on any machine reads about the version it actually runs.
Two variants go with it:

- `kurama agent --json` prints every subcommand, its arguments and the exit
  codes as one JSON document, read from the binary's own definition.
- `kurama agent --skill` prints an Agent Skill (`SKILL.md`) that tells an
  agent to read the guide first.

To install the Skills where Claude Code finds them:

```bash
kurama agent install    # kurama/SKILL.md and kurama-api-<name>/SKILL.md under ~/.claude/skills
```

`agent install` writes a file only when its content changed and leaves every
other directory alone. It skips an API that has no description and says why.
It also takes `--dir DIR`, `--offline` (cached descriptions only), `--dry-run`
and `--json`.

## Shell exports and command isolation

For an AWS profile, `kurama env` exports `AWS_ACCESS_KEY_ID`,
`AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `AWS_SESSION_EXPIRATION`,
`AWS_REGION` and `AWS_DEFAULT_REGION`. It also sets `KURAMA_AWS` to the
profile name, and `AWS_READONLY_SESSION` in read-only mode. Without the shell
integration, `eval "$(command kurama env dev)"` does the same.

Each switch first unsets stale credential and profile variables, including
`AWS_CREDENTIAL_EXPIRATION` and `AWS_DEFAULT_PROFILE`.
`AWS_CA_BUNDLE` is kept, because it controls TLS.

For an `[auth.*]` source, `kurama env` exports the token into the source's
`env_var` -- or, for a `kind = "secrets"` source, each secret into its own
variable. It also sets `KURAMA_AUTH` to the source name and `KURAMA_AUTH_VAR`
to the variables' names, space separated. `kurama unset` clears the variables that
this one names and reads no configuration, so it works after a variable was renamed
or removed there, and with a file that does not load.

`kurama exec` sets the same variables for one command only, then replaces
itself with that command. The command inherits what the shell holds of another source,
and its `KURAMA_AUTH_VAR` names both. The exit code and signals are the command's own.

## The AWS console

`kurama console` hands the sign-in URL to the browser and prints it nowhere:
for 15 minutes, whoever opens that URL is signed in with the role. When the
browser does not open, or it is on another machine, `--no-browser` prints the
URL on stdout instead; an agent's run is refused it, and asks you before the browser
opens. The console opens in the `region` of the profile in `~/.aws/config`, or in that
of `[default]` where the profile has none; without either the console chooses. It stays signed in
as long as the role credentials last, an hour by default; `duration_seconds` of the
profile in `~/.aws/config` makes them last longer, up to what the role allows.

## Exit codes and error output

A failure prints one `error[CODE]: message` line on stderr, sometimes
followed by a `hint:` line.

| Exit code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | Tool error (a network failure, a jq error) |
| `2` | Usage: an unknown profile or API, invalid configuration, a verb the source's kind does not support, no terminal for the TUI, or a command `exec` cannot start. A bad argument prints clap's usage text without an `error[CODE]` line, unless the subcommand reports usage errors itself (`usage_error` in `kurama agent --json`) |
| `3` | A person must act; follow the hint (`kurama login <source>` or `kurama preset setup <ID>` in a terminal, `op signin`, unlock the keychain) |
| `4` | The remote side rejected the request: AWS, an authorization server, or an HTTP status outside 2xx |

`exec` returns the launched command's own exit code. `Ctrl-C`, SIGTERM and
SIGHUP end a run within about a second, with the `op` and
`session-manager-plugin` it started, and a shell reports 128 + the signal (130
for `Ctrl-C`). While a `db` or `data` statement is running, `Ctrl-C` alone stops
the statement instead, which is reported as `error[DB_FAILED]` or
`error[DATA_FAILED]`.

On stderr are kurama's own lines (`# ...`), the error and its hint. There are log
lines only when you ask for them, with `RUST_LOG` or `[core] log_level`. Set
`KURAMA_LOG_FORMAT=json` to get one JSON log object per line.
`RUST_LOG` takes comma-separated `target=level` directives
(`kurama=debug,hyper=trace`), a bare level for every target, or a bare target
for everything it logs; a directive whose level is not one is named on stderr
and left out. The `trace` messages of the AWS SDK are never written, as they can
hold secrets.
stdout carries only data: the export script, JSON, the status table, or the
output of the command run by `exec`.
