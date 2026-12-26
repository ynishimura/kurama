<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/"><img src="docs/assets/kurama-cover.png" alt="Kurama 鞍馬 — AWS, APIs and SQL" width="100%"></a>
</h1>

<p align="center">
  <strong>Switch AWS roles, call APIs, and query data from your terminal or AI agent.</strong><br>
  Kurama is a Rust CLI and interactive terminal UI for macOS and Linux.
</p>

<p align="center">
  <a href="README.ja.md">日本語</a> ·
  <a href="https://ynishimura.github.io/kurama/#watch">Interactive demo</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#built-for-coding-agents">For agents</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="https://ynishimura.github.io/kurama/commands.html">Commands</a>
</p>

**Try it without credentials.** Install with Homebrew and read the built-in
guide. Neither an AWS account nor an API key is needed for this step.

```sh
brew install ynishimura/tap/kurama
kurama agent
```

[Other installation options](#installation) · [Platform requirements](#requirements) · [Latest release](https://github.com/ynishimura/kurama/releases/latest)

<a href="https://ynishimura.github.io/kurama/#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.png">
    <img src="docs/assets/kurama-tour.gif" width="100%" alt="Three sample commands show the selected GitHub account, the AWS account behind dev and the total for shipped orders in a CSV.">
  </picture>
</a>

*The demo uses sample data. Choose a command on the [interactive page](https://ynishimura.github.io/kurama/#watch) to pause, replay, or copy it.*

## Features

| What do you want to do? | Run this | Setup |
| --- | --- | --- |
| Find a profile, check its region, and switch roles | `kurama` then `Ctrl-K` | [Interactive TUI](#interactive-tui-mode) |
| Run the AWS CLI in one account | `kurama exec dev -- aws s3 ls` | [AWS profiles and MFA](#configuration) |
| Open the AWS console as a role | `kurama console dev` | [Shell and console](#usage) |
| See your GitHub login | `kurama api github /user --jq .login` | None: [it asks for a token once](#make-your-first-switch) |
| Explore endpoints and copy a repeatable command | `kurama api github` | [OpenAPI explorer](#openapi-explorer) |
| Count rows with embedded DuckDB | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [CSV, JSONL and Parquet](#file-analysis) |
| Browse a bucket | `kurama` then `s` | [S3 browsing](#s3-browsing) |
| List tables in a database | `kurama db app --tables` | [SQLite, PostgreSQL, MySQL, Aurora DSQL](#databases) |

Replace `dev` and `app` with your configured names.
Run `kurama status` to see them. For a local query, use the path to your own file.

<details>
<summary>Watch the terminal UI and OpenAPI explorer in action</summary>

<p align="center">
  <img src="docs/assets/kurama-tui.gif" alt="The kurama home screen: one list of AWS profiles, APIs, a database, a bucket and a file, searched for google, then Ctrl-K opening the app database in the database explorer, previewing a table and running a GROUP BY query" width="100%">
</p>

<p align="center">
  <img src="docs/assets/kurama-explorer.gif" alt="The OpenAPI explorer listing the Swagger Petstore operations with their request and response shape, filtering them, then sending users/get with id 1 to JSONPlaceholder and filtering the answer with jq" width="100%">
</p>

</details>

## Built for coding agents

Ask your agent **“Which GitHub account am I using?”** With the `github` API
configured, it can check the request first and then return just the login.

```sh
kurama api github /user --dry-run --json
kurama api github /user --jq .login
```

- **`kurama api` authenticates the request.** The agent can call the API without putting the token in its prompt. A response can still contain sensitive data. Select the fields you need with `--jq` and review the result before sharing it.
- **`kurama exec` passes credentials to a process.** The command and its children can read them. Use a trusted program and a narrowly scoped role. The parent shell stays unchanged.

For unattended runs, see [agent policy](#guardrails-for-agents-agent),
[audit logs](#audit-log-kurama-audit), and the [MCP server](#mcp-server-kurama-mcp).

<details>
<summary>Command discovery, Claude Code skills, and error handling</summary>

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

</details>

## Quick start

After installation, choose the workflow you need.

- **API** — Run `kurama api github /user`. The first time, kurama [asks for a token](#make-your-first-switch) and then prints the answer. Use `--dry-run --json` to preview later requests.
- **AWS** — Enable the [zsh integration](#installation) for shell switching, or run a single command with `kurama exec dev -- <command>`. The examples use an existing role named `dev`.
- **Local data** — [Query a file](#file-analysis) directly. No cloud setup is required.

### Requirements

kurama targets macOS and zsh (the default macOS shell). The MFA session cache,
the OAuth tokens and the API keys you paste live in the login keychain.

kurama also builds and runs on Linux (`x86_64` and `aarch64`, glibc). There it
gets a new MFA session or OAuth token on every run, until
`KURAMA_SESSION_STORE` names a place to keep them:

- `export KURAMA_SESSION_STORE=kernel`: the memory of the Linux kernel, in the
  persistent keyring of your user. It needs no desktop and no package, and
  serves SSH sessions and agents. Every program of the same user can read what
  is in it. An MFA session and a token end when they expire. A token that came
  with a refresh token stays until `kurama logout`. All of them end at a reboot,
  or when kurama did not run for three days. Docker's default seccomp profile
  refuses this keyring. A container that is allowed to use it shares it with
  the same user id on the host and in other containers.
- `export KURAMA_SESSION_STORE=secret-service`:
  the keyring of a desktop you trust. Install `libsecret-tools` and GNU
  coreutils and unlock the default Secret Service collection. Other
  applications with access to that collection may read the entries. SSH, agents
  and commands without terminal input skip it. A key you paste is kept only
  here on Linux, so those runs need a [reference](#secret-references) to
  1Password or AWS instead.

Set it in your shell profile, so that `kurama logout` finds what `kurama login`
kept: unsetting it deletes nothing. macOS ignores the variable.

Where nothing is kept, no plaintext cache is created. `kurama login` then still
checks that the login works and exits 0; it says that the session or token lasts
for that command only, why, and what to do. A store you asked for that fails
(locked, not installed, refused by the kernel, full, or a token over its limit
of 8192 bytes on a desktop and 32767 in the kernel) ends `kurama login` with
exit code 3 instead. `kurama status` shows `not kept` with the same reason.
Supply the 1Password service account token via `OP_SERVICE_ACCOUNT_TOKEN`.

The [Linux smoke test](.github/workflows/linux-smoke.yml)
checks the latest stable release on both architectures after the release workflow
and on manual dispatch. To repeat it on Linux with Bash, jq, coreutils and zsh,
run `bash .github/scripts/linux-smoke.sh /path/to/kurama` from a checkout.
It checks offline SQL, agent JSON, headless startup and zsh registration.
For experimental Alpine Linux source builds on x86_64 and aarch64, see
[dynamic musl builds](docs/development/setup.md#alpine-linux). No musl
binary is published. Windows is unsupported.

What you need depends on what you connect. An API key needs neither 1Password nor
AWS: kurama asks for it and keeps it.

- For AWS: the start URL of your company's IAM Identity Center, from which the
  [home screen](#interactive-tui-mode) signs in and makes the profiles. Or what
  `~/.aws/config` has already: role profiles, with access to their source credentials,
  SSO profiles, or IAM user profiles (no `role_arn`) whose own keys are the credentials
- Optional: the [1Password CLI](https://developer.1password.com/docs/cli/) (`op`)
  for `op://` secrets, and to fill in MFA codes; the item is set up in
  [Configuration](#configuration). Without an item, kurama
  [asks for the code](#mfa-session-cache) on the terminal

### Installation

Each release publishes prebuilt binaries for macOS (Apple silicon and
Intel) and Linux (x86_64 and arm64):

```bash
brew install ynishimura/tap/kurama
# or, without Homebrew, into ~/.cargo/bin:
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/ynishimura/kurama/releases/latest/download/kurama-installer.sh | sh
```

To build from source, you need the Rust toolchain from
[rustup](https://rustup.rs) (1.95.0 or newer) and `~/.cargo/bin` on `PATH`:

```bash
git clone https://github.com/ynishimura/kurama.git
cd kurama
cargo xtask install-signed        # -> ~/.cargo/bin/kurama
```

`install-signed` builds the binary, signs it with a stable local identity and
installs it. It then asks once for your login keychain password, so that this
build can read the keychain entries kurama uses. After that, a rebuild does
not bring the dialog back. `docs/development/setup.md` covers the one-time
certificate setup. `cargo install --locked --path . --features bundled-duckdb`
also works, but it replaces the signature, so the keychain asks again.

For development, a default `cargo build` links a pinned official DuckDB
library, which `mise run setup` downloads and verifies, instead of compiling
DuckDB; `--features bundled-duckdb` compiles it, as releases do.
`--no-default-features` leaves out DuckDB and the httpfs download and keeps
AWS, API, database, S3 and terminal workflows. See
[development builds](docs/development/setup.md#development-builds).

In Bash, add `eval "$(kurama init bash)"` to `~/.bashrc`. This enables
`kurama env`, `kurama unset` and offline completion of simple words.
Use `kurama init bash --completion-only` to print just the completer.

For zsh, add one line to `~/.zshrc`, after `compinit`:

```zsh
eval "$(kurama init zsh)"
```

This defines a `kurama` shell function, so exported credentials land in the
current shell, and registers tab completion. Open a new shell and check:

```bash
kurama --version
whence -w kurama   # kurama: function
```

Tab completion covers:

- credential source names for `env`, `exec`, `login`, `logout` and `status`
- AWS profile names for `console` and auth source names for `token`
- API names and operation IDs for `api`, database names for `db`
  and workspaces for `data`
- files, where a command takes one: `kurama api ./op`, `kurama db app`,
  `kurama data ./sales`. Where a configured name begins with the word, that name
  is offered instead; `./` leads to the files

Each candidate comes with a description. For an operation, `-P` offers
`name=` with no trailing space, required parameters first, and skips names
already given. After `=`, it completes enum values, booleans, defaults and
examples from the description.

`--jq` completes response fields from the API's `openapi` description,
including paths such as `.content[].name` and quoted expressions such as
`'.content[] | select(.na'`. The word stays open, so you can keep typing an
unfinished quoted expression. For a plain path, the response is the one for
the `-X` method, or for POST when `-d` is given and GET otherwise. With
`--include`, fields are placed under `.body`. This needs `openapi` on the API
profile. An empty schema, or one that is only a dictionary, has no
candidates. Response schemas are followed to depth 6, and only the first
`oneOf` / `anyOf` branch is used. Candidates follow the schema even when the
actual response differs, and transformed output such as `map({a: .x}) | .[0].`
is not inferred.

Completion reads the configuration and local or cached OpenAPI files, so a
description at a URL that has not been cached yet has no operation
candidates. Completion never authenticates, fetches a description, or changes
the cache.

The completer calls the binary that printed the script by its absolute path,
bypassing the shell wrapper. Re-run the `eval` line when you switch binaries.
`kurama init zsh --completion-only` prints only the completion script, for setups that
manage `fpath` themselves.

### Make your first switch

```bash
kurama status                # See the profiles of ~/.aws/config and ~/.aws/credentials
kurama env dev               # Export temporary credentials into this shell
kurama unset                 # Clear the credentials when you are done
```

No profile yet, or prefer a picker? Run `kurama` in a terminal: Enter on `aws`
[connects it](#interactive-tui-mode) from the start URL of your company's IAM Identity
Center. In scripts and agents, start with `kurama exec dev -- <command>`.

<p align="center">
  <img src="docs/assets/kurama-first-run.png" alt="kurama with nothing configured: a list of AWS and fifteen providers to connect, aws selected, what it asks for and what it gives on the right" width="100%">
</p>

For an API, call it. Nothing has to be configured first:

```bash
kurama api github /user
```

The first time, kurama shows the page where the token is made and asks for it. The
token is not shown while you paste it. kurama tries it with one read, keeps it in the
login keychain, writes only its name into config.toml, and then answers your call.
`elevenlabs`, `openai`, `slack`, `contentful` and `fireworks` work the same way, and so
do `kurama exec`, `env`, `token` and `login`. `linear` does too, but its key is kept
before anything tried it: your call is the first to send it. A provider that needs more
than a key, such as `jira`, ends with the command that takes the rest. Without a person
at the terminal nothing is asked, and the error names the command to run.

`kurama preset setup github` does the same up front, adds kurama's Skill for Claude
Code, and says what to run next wherever it stops. It also takes a token that
1Password or AWS has already, as its [reference](#secret-references):
`--set secret=op://Agent/kurama-github/credential`.

Then `kurama agent recipes` prints the recipes an agent can follow, such as finding
why an AWS Lambda function fails from its logs and the repository's recent
changes, read only.

<details>
<summary><strong>Updating and uninstalling</strong></summary>

### Updating

```bash
brew upgrade kurama                          # a Homebrew install
cd kurama && git pull && cargo xtask install-signed   # a build from source
```

To update a shell-installer install, run the installer again. Then open a new
shell (or re-run the `eval` line) so the wrapper and completions come from
the new binary. A new binary may ask for keychain access once per entry; see
[Keychain prompts](#mfa-session-cache).

Grant that first access from a terminal. macOS grants keychain access per
binary signature, and without a terminal there is no prompt to approve. In
that case the read fails with
`macOS denied this build access to the keychain entry`, `kurama status`
reports the session as `unreadable`, and `env` / `exec` get a fresh MFA
session instead of reusing the cached one. A key you pasted cannot be fetched
again, so a run that needs it stops with exit code 3. One approval in a terminal
fixes this; `kurama login <source>` asks for it.

### Uninstalling

```bash
kurama logout --all      # remove the MFA sessions and OAuth tokens of what is configured; it names the keys you pasted
kurama logout <source>   # remove a key you pasted, once for each
brew uninstall kurama    # or: cargo uninstall kurama, or rm ~/.cargo/bin/kurama
```

Log out before you remove the binary: nothing else removes what is in the
keychain. `logout --all` takes the MFA devices from `~/.aws/config` and the sources
from config.toml. What is left of a source
whose section is gone goes with `kurama logout <source>` too; Keychain Access has
the pasted keys under the service `kurama-secret` and the tokens under
`kurama-token`.

Then remove the `eval "$(kurama init zsh)"` line from `~/.zshrc`. Your
configuration stays in `~/.config/kurama/`.

</details>

## Usage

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

For agents and scripts, the [automation guide](docs/agents/kurama/start.md)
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

<details>
<summary><strong>Shell exports and command isolation</strong></summary>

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

</details>

`kurama console` hands the sign-in URL to the browser and prints it nowhere:
for 15 minutes, whoever opens that URL is signed in with the role. When the
browser does not open, or it is on another machine, `--no-browser` prints the
URL on stdout instead; an agent's run is refused it. The console stays signed in
as long as the role credentials last, an hour by default; `duration_seconds` of the
profile in `~/.aws/config` makes them last longer, up to what the role allows.

### Exit codes and error output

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

### Interactive TUI Mode

`kurama` without a command opens the home screen. It shows:

- a header with the mode badges;
- one list. First comes what you can use, whatever its kind: AWS profiles, APIs,
  databases, data, S3 connections and the files found here. Each row says whether
  you can use it now: `ready`, with the time left where a login ends, or what it
  needs first, such as `needs login`, `needs a key` or `needs an MFA code`. It says
  nothing where kurama does not know, such as for a key it reads from 1Password on
  each use. A `*` marks what this shell holds. What you can connect follows, marked
  `+`;
- a detail pane for the selected row, on terminals at least 100 columns wide, with
  its session or token as `kurama status` reports it;
- one row of key hints, which names what Enter does to the selected row.

Enter leads to the use of the row:

- on an AWS profile, it exports the credentials of its role, like `kurama env`, or
  the profile's own access keys when it has no role.
  When no 1Password item has the MFA code, a dialog asks for it. Where the login of an
  SSO profile is missing or has ended, the browser opens for it first. The header shows how
  long the selected profile's MFA session has left, with a warning under 15 minutes;
- on an API, a database, a Data workspace or an S3 connection, it opens that
  explorer, and quitting the explorer returns to the row. When an API's login is
  missing or has ended, `kurama login` runs first, which also asks for a pasted key
  that is not kept here. For an API without a description it says how to call it;
- on an Auth source, it runs `kurama login`;
- on a file found here, it opens the database explorer for SQLite, the OpenAPI
  explorer for an API description, and the data explorer on the first rows of the
  others;
- on what is marked `+`, it connects it, as described below. `aws` is there while you
  have no profile. `claude-code` is there once a profile or an API is connected, while
  Claude Code is used on this machine (`~/.claude`) and does not have kurama's Skill:
  Enter runs `kurama agent install --offline`.

Tabs under the header narrow the list to AWS, Auth, API, DB, Data or S3 (keys
`1`-`6`, or `Tab`), and `0` shows all of it again. An Auth source that an API uses is
listed on the Auth tab only: the API's row shows the same login. Showing the list
and switching tabs call nothing.

Nothing has to be configured first: the SQLite, CSV, JSONL and Parquet files of the
current directory are listed, and its `openapi.*` and `swagger.*` files (JSON or
YAML), marked `found here`. Only their names and sizes are read, subdirectories are
not searched, and at most 1,000 files of a kind are listed.

To connect AWS, you need the start URL of your company's IAM Identity Center, which is
the page where you choose an AWS account. No AWS CLI is needed and no file is edited by
hand:

1. Paste the start URL. Where it does not say the region, such as
   `https://<company>.awsapps.com/start`, kurama asks for it and says where it is shown.
   A region that is not the one of the Identity Center brings the question back.
2. Approve the sign-in in the browser. Where none opens, there is a page and a code to
   use on another machine.
3. Mark the roles you use with <kbd>Tab</kbd>, and type to find one; <kbd>Enter</kbd>
   goes on. With one role in all there is nothing to choose. <kbd>Ctrl-R</kbd> logs in
   again, for when the browser was signed in as somebody else, or the login ended and
   the screen says how many accounts could not be read.
4. <kbd>Ctrl-S</kbd> adds the lines on the screen to `~/.aws/config` (or
   `AWS_CONFIG_FILE`): the `[sso-session]`, unless it is there already, and a profile for
   each role, named after its account and the role, such as `acme-prod-reader`. Its
   region is that of your `[default]` profile, or else that of the Identity Center. They
   are the lines `aws configure sso` writes, and what the file had stays as it is. The
   first new profile is then selected, and <kbd>Enter</kbd> gives its credentials.

With access keys in place of Identity Center, the same dialog says what to run, and the
list is read again once you close it. In the China regions, run `aws configure sso`.
`a` and `connect aws` in the palette connect more roles, or another Identity Center,
later.

The providers to connect are the ones `kurama preset` ships sections for. One that
has an API is not listed any more; `a` offers all of them in the palette, for a second
account, where each is `connect github`. Enter on one writes the sections
`kurama preset setup` writes, without the options. It stops there: it does not
install the Agent Skill for Claude Code.

1. It asks for what the preset needs, one question at a time, with the
   provider's page to create a token or an OAuth client. Paste the token or client
   secret there: the screen shows dots. Or type the reference of one that 1Password
   or AWS has, with an example for each this machine can read. Where nothing would
   keep a key, only a reference is taken. When the API's name is taken, it asks for
   another one first, which also names a credential of its own for the second account.
2. It shows the TOML it would add, and the scopes an `[auth.*]` it signs in with
   would get. Nothing is sent, kept or written until you press <kbd>Ctrl-S</kbd>; Enter
   does nothing there. <kbd>Esc</kbd> goes one step back, and out of the
   first one without a change.
3. It tries a pasted token with one read of the provider. A token the provider refuses
   is asked for again, and nothing is kept; the screen names the command that keeps
   one untried. Otherwise it keeps the token in the login keychain, writes the sections
   and selects the API's new row, where Enter signs in if that is needed and opens the
   explorer. For an API without a description it says how to call it.

A command that fails leaves its error and hint on the screen, and dismissing
them returns to the row, search and modes you left. So does `Ctrl-C` while a login
waits for the browser or a command asks for a key or an MFA code: it gives that up,
not kurama.

The mouse works in every screen. The wheel moves the list, the result or the
text under the pointer, and a click selects a row, a cell or a tab. A click
never starts anything: Enter does. To select text with the mouse, hold Shift while you drag (Option in
iTerm2, Fn in Terminal.app), or leave the mouse to the terminal:

```toml
[tui]
mouse = false
```

Set `NO_COLOR=1` to use the home screen and the explorers without colors.
Selections and enabled badges stay bold. An empty `NO_COLOR` keeps the normal
palette. With `TERM=dumb`, or in an agent's run, every TUI entry point
exits 2 with a hint before it takes over the terminal. In that environment,
use `kurama status`, `kurama env <profile>`, `kurama api <API> --ops` or
`kurama db <DB> --tables` instead.

<p align="center">
  <img src="docs/assets/kurama-home.png" alt="The kurama home screen: one list of six AWS profiles, three APIs, a database, a bucket and a CSV file with the state of each, then the providers to connect; dev selected in lapis, its role and region on the right, key hints below" width="100%">
</p>

The screens use 24-bit color from a traditional Japanese palette: lapis
(ruri) for the title and the selection, dayflower blue (tsuyukusa) frames,
pale green-blue (asagi) keys and titles, and young bamboo, kerria and crimson
for states. On a light background they use darker shades of the same colors:
kurama asks the terminal for its background as the first screen opens, and a
terminal that does not answer gets the colors for a dark one.

| Key | Action |
| --- | --- |
| <kbd>↑</kbd> <kbd>↓</kbd> / <kbd>j</kbd> <kbd>k</kbd> | Move; <kbd>Home</kbd> <kbd>End</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> jump |
| <kbd>/</kbd> | Search the list by kind and name, and a provider to connect by its description too, in any order. Type to filter, Backspace to edit, Esc to clear. <kbd>Enter</kbd> selects the row it found and keeps the filter: <kbd>/</kbd> edits it again and <kbd>Esc</kbd> clears it |
| <kbd>0</kbd>-<kbd>6</kbd> / <kbd>Tab</kbd> | Show all of the list, or its AWS, Auth, API, DB, Data or S3 rows alone |
| <kbd>Ctrl-K</kbd> / <kbd>:</kbd> | Go to any profile, source, API, operation, database or bucket, or run an action by name: `console dev`, `login github`, `connect linear` |
| <kbd>a</kbd> | Connect AWS or a provider, or more of one that is connected |
| <kbd>Enter</kbd> | Use the selected row, or connect it |
| <kbd>r</kbd> | On an AWS profile: toggle read-only mode |
| <kbd>Esc</kbd> | Stop a role that is being assumed or a console that is opening. Nothing of it reaches the shell |
| <kbd>o</kbd> | On an AWS profile: open the role’s AWS Console and keep browsing profiles. Select another role and press <kbd>o</kbd> again to open it too. A role in another AWS account opens only when multi-session support is turned on in the AWS Console. |
| <kbd>c</kbd> | On an AWS profile: toggle opening the console when <kbd>Enter</kbd> assumes a role for the shell |
| <kbd>?</kbd> / <kbd>F1</kbd> | Show help |
| <kbd>q</kbd> / <kbd>Ctrl-C</kbd> | Quit; over the help or an error, <kbd>q</kbd> closes it |

## Configuration

kurama reads `~/.config/kurama/config.toml`; set `KURAMA_CONFIG_PATH` to use
another file. Every key is optional. The file has these sections:

- `[core]`: settings that do not depend on a provider;
- `[aws]`: AWS settings;
- `[onepassword]`: the 1Password CLI;
- `[auth.<name>]`: credential sources that are not AWS profiles, such as
  OAuth clients and API keys issued elsewhere;
- `[api.<name>]`: the APIs those sources are used with;
- `[tui]`: whether the screens [take the mouse](#interactive-tui-mode).

An unknown key stops kurama with `error[CONFIG_INVALID]`, naming the key and
its line. A `KURAMA_CONFIG_PATH` that points to a missing file fails the same
way. In both cases the hint names the file in use.

`kurama config check` (`--json` for agents and CI) lists every problem in one
run: one per section, each with its line and the code the failing command
would print. It also reports the file in use and what chose it, and the state
of each `openapi` description. It reads a local file or a URL's cached copy,
and fetches nothing. It exits 2 with `CONFIG_INVALID` when any problem is an
error.

A secret written out in the file is such an error: only a
[reference](#secret-references) names one, and the message does not repeat
the value.

The `config` subcommands also edit the file:

- `kurama config add --file FILE|-` appends new sections after the file's own
  bytes. Several sections that refer to each other can be added at once. It
  refuses a section the file already has, and a literal secret.
- `kurama config set PATH VALUE` changes one key inside a section. VALUE is a
  TOML value, or a string without quotes (`debug`, `https://api.example.com`), and
  an array is replaced whole. `config set --file FILE|-` replaces whole sections, the ones the input names.
- `kurama config unset KEY...` removes keys, so their defaults apply.
- `kurama config remove SECTION...` removes sections. It refuses to remove an
  `[auth.*]` that a remaining API still uses, and it never removes an auth
  together with the API that used it.
- `kurama config show [PATH]` and `config list [SECTION]` print what is
  saved, with literal secrets redacted.

An edit changes only what it names: the other values, comments and order
stay. The whole result is checked once, before the single write. `--dry-run`
prints the changed lines, with literal secrets redacted, and writes nothing.
The file's mode and a symbolic link at its path are kept, and a file you made
read-only is not replaced. A save that fails is `CONFIG_WRITE_FAILED` (exit 1).

`kurama preset` lists the providers kurama ships sections for:

- GitHub, with a token or an OAuth app;
- Google Sheets, Docs and Drive;
- Linear, with an API key or an OAuth app;
- ElevenLabs, OpenAI and Fireworks, with an API key;
- Slack, with a bot token;
- Contentful, with a personal access token;
- Jira, with an API token over HTTP Basic;
- Zendesk, with an OAuth client credentials grant;
- Backlog, with an API key in the query string.

`kurama preset setup <ID> [--set <key>=<value>]...` takes one preset from
nothing to a first answer and reports each step as `done`, `planned`,
`needs_action`, `failed` or `skipped`, with the command to run next:

1. It appends the preset's sections through the same writer as `config add`.
   The TOML is expanded in full, with a comment naming the preset, so the
   file itself shows every URL a credential is sent to. The file's bytes and
   comments are kept, an `[auth.*]` the file already has is reused only when
   its contract matches the preset's (scopes it lacks are added to it in the
   same save), `--as` renames the API and `--auth-as` the auth, and the result is
   checked whole before the one write. An `[api.*]` that is already there is
   kept as it is, so a second run resumes where the first stopped.
   In a terminal it asks for a token or client secret that `--set` does not name. A
   token is tried first, with the read of step 4: one the provider refuses is asked
   for again, and without an answer of the provider nothing is kept or written. One
   that the provider knows and does not allow that read (HTTP 403) is kept. An
   OAuth client secret cannot be tried alone: it is kept untried, and kurama says
   so. Where a key is kept already, Enter alone takes that one. Without a person at a terminal it stops with exit code 3 and the command to
   run.
2. It reads config.toml back and says whether the credential can be used
   without a person (a login it needs is the next step).
3. It writes kurama's Agent Skill to `~/.claude/skills/kurama/SKILL.md`.
4. It sends the preset's example as one GET, held to the `[agent]` policy and
   audited like `kurama api`.

A failure keeps its usual code: a locked 1Password is `SECRET_UNAVAILABLE`, a
missing login `OAUTH_LOGIN_REQUIRED`, a rejected credential `API_HTTP_ERROR`.
`--dry-run` only plans and checks the sections and prints their TOML, writing
and sending nothing; `--offline` does everything but the read, so it keeps a token
that nothing has tried. That is also the way to keep a token with so few
permissions that the provider refuses the read with HTTP 401.

```toml
[core]
log_level = "info"             # logs of kurama on stderr: off (default), error, warn, info, debug or trace; RUST_LOG wins

[aws]
# Optional: the proxy kurama's own STS requests go through (see "STS through a proxy").
sts_proxy = "socks5h://proxy.example.com:1080"

[aws.session_name]
# Role session name template. Placeholders: {prefix}, {profile}, {readonly}, {role}, {account}.
# {readonly} expands to readonly_indicator in readonly mode; otherwise it is
# removed together with one adjacent hyphen.
template = "{prefix}-{readonly}-{profile}"
prefix = "kurama"
readonly_indicator = "ro"

[aws.session_cache]
enabled = true      # Reuse MFA-authenticated IAM-user sessions (default)
duration = 43200    # Seconds; 900..=129600, independent of role duration

[onepassword]
enabled = true
cli_path = "op"
# Item with access_key_id, secret_access_key and a one-time password field.
item_name = "my-aws-credentials"
# Optional: vault to search. Required when using a 1Password service
# account (OP_SERVICE_ACCOUNT_TOKEN); narrows the search otherwise.
vault = "Agent"
# Optional: seconds op may take when nobody is at the terminal (default 30).
# Reaching it fails (SECRET_UNAVAILABLE, or MFA_PROVIDER_FAILED for a TOTP
# code) instead of hanging. With a terminal the approval takes as long as the
# person needs. Must be at least 1.
timeout = 30
# Optional: macOS keychain service holding a 1Password service account token, read
# for the current user and passed to op as OP_SERVICE_ACCOUNT_TOKEN, so an
# unattended run never waits for a biometric prompt. A token already in the
# environment wins. Add one with:
#   security add-generic-password -a "$USER" -s OP_SERVICE_ACCOUNT_TOKEN -w
service_account_keychain = "OP_SERVICE_ACCOUNT_TOKEN"

[onepassword.mappings]
# Optional: another item. The AWS keys are looked up by the profile's name,
# then by its source_profile; the one-time password by the MFA serial ARN,
# then by the user name in it.
work = "work-aws"

[auth.github]                  # an OAuth 2.0 source; the name must not be an AWS profile name
kind = "oauth"                 # optional: the default
grant_type = "authorization_code"   # or device_code, client_credentials
auth_url = "https://github.com/login/oauth/authorize"
token_url = "https://github.com/login/oauth/access_token"
client_id = "Iv1.xxxxxxxx"
client_secret = "op://Agent/GitHub OAuth App/client_secret"   # op://, aws-secrets://, aws-ssm:// or keychain://github
scopes = ["repo", "read:user"]
env_var = "GITHUB_TOKEN"       # kurama env / exec put the token here; default KURAMA_TOKEN
# redirect_port = 8080         # fixed loopback port; default: an ephemeral port

[auth.google]
kind = "oauth"
grant_type = "device_code"
issuer = "https://accounts.google.com"   # endpoints from OpenID Connect discovery
client_id = "..."
scopes = ["openid", "email"]

[auth.elevenlabs]              # an API key issued elsewhere: no grant, nothing cached
kind = "token"
token = "keychain://elevenlabs"   # the key you paste at `kurama login elevenlabs`; or op://, aws-secrets://, aws-ssm://. A literal is refused
header = "xi-api-key"          # holds the key alone; default Authorization, which holds "Bearer {token}"; `format` says otherwise
env_var = "ELEVENLABS_API_KEY" # kurama env / exec put the credential here; default KURAMA_TOKEN

[auth.jira]
kind = "token"
token = "op://Agent/kurama-jira/credential"
username = "me@example.com"    # instead of header/format: HTTP Basic, the credential as the password

[auth.backlog]
kind = "token"
token = "op://Agent/kurama-backlog/credential"
query = "apiKey"               # instead of header/format/username: the credential in this query parameter;
                               # an error message names the URL without its query

[auth.example-login]           # values for the environment of `kurama exec`: no request, no grant, nothing cached
kind = "secrets"
[auth.example-login.env]       # VARIABLE = reference; a literal, AWS_* and KURAMA_* are refused
SITE_USER = "op://Agent/<item-id>/username"
SITE_PASS = "op://Agent/<item-id>/password"
SITE_OTP = "op://Agent/<item-id>/one-time password?attribute=otp"

[api.github]
description = "GitHub REST API"
base_url = "https://api.github.com"
auth = "github"                # default: the [auth.*] with the same name, else no authentication
openapi = "https://raw.githubusercontent.com/github/rest-api-description/main/descriptions/api.github.com/api.github.com.json"
headers = { Accept = "application/vnd.github+json", "X-GitHub-Api-Version" = "2022-11-28" }
                               # sent with every request, the explorer's too, and for a description or GraphQL
                               # introspection on the origin of base_url; -H replaces one of the same name in a call.
                               # Authorization and other credential headers are CONFIG_INVALID, and so is a
                               # value that is not printable ASCII on one line

[api.internal]
base_url = "https://api.example.com"
openapi = "~/specs/internal-swagger.yaml"   # a local file (absolute or ~): OpenAPI 3.x or Swagger 2.0, JSON or YAML
# openapi = "https://api.example.com/openapi.json"
# openapi_auth = true          # fetch the URL with the API's own credential; it must be on the origin of base_url
# max_response_bytes = 1073741824   # the longest response that is read, of openapi's URL too; default 268435456 (256 MiB), none with --output
auth = "google"                # a source with a different name than the API

[api.apigw-dev]                # an AWS API: requests are SigV4-signed with the profile's role credentials
description = "Member API dev"
base_url = "https://abc123.execute-api.ap-northeast-1.amazonaws.com/prod"
aws_profile = "dev"            # exclusive with auth
# service = "execute-api"      # only when the host does not name them (a custom domain);
# region = "ap-northeast-1"    # --service / --region on the command line win
```

STS requests are signed for the region the selected profile gets, its own or
that of `[default]`, and without either for that of its `source_profile`. The role session duration comes from `duration_seconds` in
`~/.aws/config` (3600 seconds when absent), and its `external_id` is sent for a
trust policy that asks for one. Read-only mode attaches
`arn:aws:iam::aws:policy/ReadOnlyAccess`.

The AWS SDK assumes the role of a profile that says itself where its
credentials come from (`web_identity_token_file`, `credential_source`), and a
role that only `~/.aws/credentials` names. No
1Password item and no other profile's keys sign for it, nor for a role whose
`source_profile` leads to it. `credential_source = Environment` gives a role no
keys: kurama clears the AWS variables of its environment first. The SDK sends `role_session_name` and,
except with a token file, `external_id`, but no `duration_seconds` (the session
lasts an hour), no MFA code and no policy, so `--readonly` is refused
(`PROFILE_INVALID`).

A profile with `sso_account_id` and `sso_role_name` gets its role from IAM
Identity Center, with an `sso_session` or with an `sso_start_url` of its own. The
[home screen](#interactive-tui-mode) makes such profiles from the start URL.
Where its login is missing or has ended, a run at a terminal opens the browser
and goes on once you approve it there; after some minutes without an answer it
gives up. `kurama login NAME` signs in up front, `--force` even where the login is still valid. Add
`--no-browser` for a page and a code to enter on another machine. A run without
a terminal, or an agent's, opens nothing: it exits 3 and names `kurama login
NAME`. `kurama status` shows the account, the role and how long the login lasts.

The login is a file in `~/.aws/sso/cache` that the AWS CLI and the AWS SDKs read
and write too. `aws sso login` and kurama use the login of each other, and
`kurama logout` leaves it alone. With an `sso_session` kurama renews it without
you, until IAM Identity Center ends the session. Settings the AWS SDK
refuses, such as an `sso_region` beside an `sso_session`, are named with the
reason by `kurama status --ready` and by the run. Nothing else signs
for such a profile, and nothing narrows its role: `--readonly` is refused here too.

The AWS profiles are those of `~/.aws/config` and `~/.aws/credentials`. As in the
AWS CLI, the second file counts first for the region and for where the credentials
come from (`role_arn`, `source_profile`, SSO settings and the like); `mfa_serial`,
`duration_seconds` and the `external_id` kurama sends count in the first alone. No
1Password item signs for a name only the second has. A `source_profile` that is a
role itself and has an access key signs with that key; its role is not assumed first.
A profile without `role_arn` is used as an IAM user: no AssumeRole, the
long-term keys it signs with (its 1Password item from `[onepassword]` /
`[onepassword.mappings]`, else its own entry in `~/.aws/credentials`) are
what `env` exports and `exec` hands over, with no session token. With
`mfa_serial` it gets an MFA session instead (GetSessionToken with an MFA
code), cached and reused like every MFA session. Such a profile
has no role session to narrow or to sign in with, so `--readonly` is refused
(`PROFILE_INVALID`) and so is `console` (`KIND_UNSUPPORTED`); `kurama status`
reports it with `"auth": "iam_user"`.

`issuer` excludes explicit `auth_url` / `token_url` / `device_auth_url`, and
`auth` excludes `aws_profile`. Each of these URLs, and each endpoint a
discovery document names, must use `https://`. `http://` is accepted only for
`localhost` or a loopback address, because otherwise the grant credentials
(client secret, code, refresh token, device code) would cross the network in
the clear. `kind` decides which keys a source takes; a key that belongs to
the other kind is refused with its line.

For OpenID Connect discovery, copy the provider's exact `issuer`, including
any path or trailing slash. A missing or different issuer stops discovery
before kurama reads the client secret or uses the advertised endpoints.

A `kind = "token"` source has no grant and no token store entry.
`kurama api` reads the reference on every call and sends the credential in
one of three ways: in `header` (shaped by `format`), over HTTP Basic with
`username`, or in the `query` parameter. It does not retry after a 401. For
such a source:

- `kurama token` prints the value;
- `kurama env` and `kurama exec` put it in `env_var`, and `exec --env-var NAME` in NAME;
- `kurama login` and `kurama logout` have nothing to do;
- `kurama status` reports it as `not_checked`, because it resolves no secret.

With `token = "keychain://<source>"` the key is the one you paste:

- `kurama login <source>` says which hosts config.toml sends it to, asks for it
  without showing it and keeps it in the login keychain; one that is there stays,
  and `--force` asks for a new one, which is what helps when the provider refuses it.
  Enter alone leaves the one that is there;
- `kurama logout <source>` removes it, also when its section is gone. `kurama logout
  --all` leaves it and says so;
- `kurama status` shows `stored`, `none` or `unreadable`, and `--ready` the command
  that asks for it;
- in an agent's run, `kurama api` and `kurama exec` use it, and `kurama token`
  and `kurama env`, which would print it, and `kurama logout`, which would remove
  it, are refused.

A `kind = "secrets"` source is for a command that needs several secrets in
its environment, such as a browser automation tool getting past a login
screen. Every reference under `env` is read when `kurama exec` or
`kurama env` runs, and the command starts only after all of them were read;
the first that cannot be read fails the run with its `SECRET_*` code. Fields
of one 1Password item are one `op` call, and an `?attribute=otp` reference
is read fresh for each run. For such a source:

- `kurama exec <source> -- <cmd>` runs `<cmd>` with every variable set, and
  `kurama env` exports them into the shell;
- `kurama token`, `console` and `--readonly` are refused (`KIND_UNSUPPORTED`),
  and an `[api.*]` cannot use it as `auth` (`CONFIG_INVALID`);
- `kurama login` and `kurama logout` have nothing to do;
- `kurama status` lists its variable names, never a value, as `not_checked`.

`kurama exec` removes the parent's `OP_SERVICE_ACCOUNT_TOKEN` before
applying the selected source's variables. An explicit mapping to that name
still works. Other environment variables can be inherited and a command
can print any value it receives. Run an autonomous agent under a separate
OS account with its own limited roles and vault access. Use an independent
approval step for sensitive actions.

### Guardrails for agents (`[agent]`)

Every command that Claude Code or Codex runs is an agent run, without any setup:
kurama knows it by the variable each of them sets on its commands
(`CLAUDE_CODE_CHILD_SESSION`, since Claude Code 2.1.172, and `CODEX_THREAD_ID`).
For another agent, set `KURAMA_AGENT=1` in its own settings; so too for an MCP
server that runs kurama, unless it is `kurama mcp`. `KURAMA_AGENT=0` before a
command makes that run a person's. Do not export it: an agent you start from that
shell would have it too. An agent can change these variables and config.toml itself,
so they are no boundary against one that means to.

An agent run is held to the `[agent]` policy; a person's run never is. A refused
call ends with `error[AGENT_POLICY_DENIED]` (exit code 3) before any credential is
read. The person can let it through with `--confirm`.

An `operationId` says neither its method nor its path, so kurama looks it up in
the API description. Where fetching that takes the API's credential
(`openapi_auth`), the cached copy decides before the fetch, however old it is.
An operation the copy does not have ends with `error[API_SPEC_UNAVAILABLE]`
(exit code 1), and one that has moved since may be refused at its old path. For
both, run `kurama api <API> --ops --refresh-spec`, which fetches the description
with that credential, lists the operations and is open to an agent, then try
again. A target given as `METHOD /path/{param}` needs no lookup. An operation
that has moved to a denied method or path is refused only after the description
was fetched again; it is not sent.

An agent run is also non-interactive, whatever its streams are. This matters
for an agent whose harness gives it a pseudo terminal: no TUI opens, stdout
gets the same bytes a pipe would, progress never rewrites a line, and no MFA
code is asked for. OAuth logins and 1Password prompts are not affected.

```toml
[agent]
allow_methods = ["GET", "HEAD"]  # the default: what `kurama api` may send
allow_paths = []                 # empty: every path; `*` is any run of characters
deny_paths = ["/admin*"]         # matched against the URL path, never the query
exec_readonly = true             # the default: `exec` and `env` of an AWS profile attach ReadOnlyAccess

[api.github]
base_url = "https://api.github.com"

[api.github.agent]               # each key named replaces the [agent] one for this API
allow_methods = ["GET", "POST"]
```

A path is held to the rules as it is sent and as a server may read it, decoded
and without `//` and `;x`: `deny_paths` refuses either reading, and
`allow_paths` needs both. An encoded `..` is refused under either rule. kurama cannot know every way a server routes, so
prefer `allow_paths` to `deny_paths`, and give an agent a token that cannot do
what you deny. The method a header names in place of the request's
(`X-HTTP-Method-Override` and its like) is held to `allow_methods` too; one that a
query or a body names (`_method=DELETE`) is not seen.

In an agent run, `db --execute --commit` needs `--confirm` whatever
`allow_write` says. `--rollback` and every `--dry-run` need nothing. To try your
rules, run `kurama api <API> <TARGET> --dry-run` yourself: it says whether an
agent's run may send the request, needs `--confirm` or is refused, and which rule
decides. With
`exec_readonly`, `exec` and `env` of an AWS profile get the role with
ReadOnlyAccess, and `--confirm` keeps its own permissions. A profile without
`role_arn` (an IAM user) or with a source of its own has no role session kurama
could attach it to, so there both are refused and need `--confirm`. A
`credential_process = kurama env <profile> --json` in `~/.aws/config` is held to
this when an agent runs the tool; what the tool may then do with the role's own
permissions needs the `--confirm` in that line.

### Diagnose a failed Step Functions execution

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
does not fit, and `kurama config check` finds it without a run. `--confirm`
cannot override this policy. The local UID identifies the OS user. Clients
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

### Audit log (`kurama audit`)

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

By default, each `api`, `exec`, `env`, `token`, `db`, `data`, `s3` and `obsidian` call
of an agent run is appended to `~/.local/state/kurama/audit.jsonl` (mode 600). `[audit] enabled`
changes that, as shown below. An entry records:

- the time, the command, and the API, source, database, workspace or S3 connection
  (`ad-hoc` for `s3 --aws-profile`, and for what an agent named that is no section of
  the configuration);
- the HTTP method and, for an OpenAPI operation, the unexpanded route template in `route`;
- the status, the exit code and the duration;
- whether an agent ran it;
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

### MCP server (`kurama mcp`)

`kurama mcp` serves kurama to an MCP client over stdio. It offers these
tools: `ready`, `list_apis`, `list_operations`, `describe_operation`,
`call_api`, `query_data` and `query_db` (read only). Each tool runs one of
kurama's own JSON commands with `KURAMA_AGENT=1`. So every call is held to the
`[agent]` policy above and recorded in the audit log. A failure returns the
same JSON error document, including the `next_actions` for a person to run.
Nothing prompts, and there is no `--confirm` over MCP. `[mcp] tools` names
a subset of the tools and `[mcp] call_timeout` (600 seconds by default)
bounds each call, over stdio and HTTP alike; the configuration is read at
start, so an invalid one stops `kurama mcp` with `CONFIG_INVALID`.

`[mcp] apis`, `databases` and `workspaces` name the `[api.*]`, `[db.*]` and
`[data.*]` sections a client reaches. The tools that list (`ready`,
`list_apis`) show those sections only, and a call of any other one, of a
SQLite file by its path or of an ad-hoc `args.from` is refused before
anything runs. `max_rows` and `max_result_bytes` cap a query whatever the
request asks for; the second also caps every other answer. A tool's answer
holds the fields that tool is permitted and no others: the file, host or
tunnel a query went through, the path a description was read from and
response headers that carry a credential stay on your machine, and a
failure is kurama's error document, never the rest of stderr (its message
can still name a path or a host). A query sends its statement as
`args.sql`; `args.file` is not offered over MCP. The command line's own
JSON is unchanged. To register it with Claude Code:

```bash
claude mcp add kurama -- kurama mcp
```

#### Remote MCP clients (`kurama mcp --listen`)

An agent that runs in the cloud cannot start `kurama mcp` on your Mac.
`kurama mcp --listen` requires a nonempty `[mcp] tools` list before it
binds a loopback address or reads the token, and the list of sections each
offered tool reaches: `apis` for the API tools, `databases` for `query_db`,
`workspaces` for `query_data`. Add only the tools and sections this client
needs. Stdio still offers all available tools and every section when a list
is omitted. A list that an offered tool needs and `[mcp]` does not have is
`CONFIG_INVALID`.
Use a dedicated configuration and a TLS reverse proxy. Set the upstream
`Host` to the loopback listener (for example `127.0.0.1:8807`). Preserve
`Origin` and `Authorization`. A public Host or any Origin is refused.
Stdio uses the top-level lists and ignores HTTP client identities.
Keep the token in a secret store and restart the server after rotating it.

```toml
# ~/.config/kurama/remote.toml, named by KURAMA_CONFIG_PATH
[mcp]
listen = "127.0.0.1:8807"
token = "op://Agent/kurama-mcp-token/credential"
tools = ["list_operations", "describe_operation", "call_api"]
apis = ["example"]     # the [api.*] sections those tools reach
call_timeout = 25

[api.example]
base_url = "https://api.example.com"

[api.example.agent]
allow_paths = ["/v1/items*"]
```

```bash
KURAMA_CONFIG_PATH=~/.config/kurama/remote.toml kurama mcp --listen
```

To separate clients on the same listener, use this configuration in place
of the previous example. Give each client a different secret and omit the
shared `[mcp] token`.

```toml
[mcp]
listen = "127.0.0.1:8807"
tools = ["list_apis", "call_api"]
apis = ["example"]
call_timeout = 25

[mcp.clients.catalog]
token = "op://Agent/catalog/credential"
tools = ["list_apis"]
apis = ["example"]

[mcp.clients.reader]
token = "op://Agent/reader/credential"
tools = ["call_api"]
apis = ["example"]

[api.example]
base_url = "https://api.example.com"

[api.example.agent]
allow_paths = ["/v1/items*"]
```

Each client's tools and sections must be a subset of the top-level lists.
An omitted resource list grants no access to that kind. For example, only
`reader` can call the API, still subject to `[api.example.agent]`.
Remove a client or rotate its secret and restart to revoke its old token.
The access log uses the configured name, so keep names free of private data.

Check that your proxy rewrites Host. See the
[listener review](docs/agents/kurama/mcp.md#listener-review-139) for rotation and access limits.

| Client | Works | How the token is passed |
| --- | --- | --- |
| ElevenLabs Agents | yes | the MCP server's secret token (a workspace member accepts the MCP Server Terms first) |
| xAI API (Grok) | yes | `authorization` of Remote MCP Tools |
| Claude API | yes | `authorization_token` of the MCP connector |
| OpenAI API | yes | `authorization` of the remote MCP tool |
| claude.ai | conditionally | a custom connector with "No sign-in" and an `Authorization: Bearer <token>` request header (a beta some organizations see) |
| ChatGPT | no | it offers OAuth or nothing, no fixed header |

Anyone with a client's token shares its permissions. Keep the agent private
and expose only APIs whose responses may reach the service hosting it.

#### Obsidian vault (`kurama obsidian`)

With an `[obsidian]` section, kurama reads an Obsidian vault through the
official Obsidian CLI (Obsidian 1.12.7+, Settings > General > Command line
interface), and `kurama mcp` adds the `obsidian_search`, `obsidian_read` and
`obsidian_files` tools. Only the folders `allow_paths` names are searched and
read; nothing is ever written, and no CLI command but `search:context`,
`read` and `files` runs. Obsidian has to be running.

```toml
[obsidian]
vault = "obsidian-brain"
allow_paths = ["Wiki/", "Daily/"]
cli_path = "/Applications/Obsidian.app/Contents/MacOS/obsidian"  # default "obsidian"
max_read_bytes = 65536   # a longer note is cut and says so
timeout = 20             # seconds per CLI call
```

```bash
kurama obsidian search "kurama" --path Wiki --json   # {"matches": [{"path", "line", "text"}]}
kurama obsidian read Wiki/kurama.md --json           # {"path", "content", "truncated"}
kurama obsidian files Daily                          # one path per line
```

A path that is absolute, holds `..` or lies outside `allow_paths` is
`OBSIDIAN_PATH_REFUSED` before the CLI runs. A note read over `--listen`
stays in the logs of the service hosting the client, as every tool result
does: name only the folders that may go there.

### Secret references

Use secret references for `[auth.*] client_secret`, `[auth.*] token`,
values under `[auth.*.env]`, `[db.*] username`, `[db.*] password` and
the tokens in `[mcp]` and `[mcp.clients.*]`.

```
op://<vault>/<item>/<field>
aws-secrets://<aws-profile>/<secret-id>[?region=<region>][#<json-key>]
aws-ssm://<aws-profile>/<parameter-name>[?region=<region>]
keychain://<source>
```

`op://` goes through the 1Password CLI. The two AWS forms read Secrets
Manager and Parameter Store with the role of an AWS profile, through the same
AssumeRole path as `kurama env`. Within one run, a tunnel, an IAM token and
every reference that name the same profile assume its role only once. A
`SecureString` is always decrypted.

`#<json-key>` takes one top-level string from a JSON `SecretString`, which is
the shape of an RDS managed secret. Reading two keys of it takes one
`GetSecretValue`. More generally, each secret is read once per process,
whichever store holds it. So two fields of one 1Password item take one
`op item get`, and one biometric prompt.

The region comes from the ARN first, then `?region=`, then the AWS profile.

`keychain://<source>` is the key you pasted for `[auth.<source>]`. Only the `token`
and the `client_secret` of that section take it. `kurama login <source>` asks for the
key, and it is kept in the login keychain under the service `kurama-secret` (on
Linux in the keyring of the desktop). config.toml never holds the key itself.
[SECURITY.md](SECURITY.md) says who can read it.

Anything else is refused with its line, and a value that may be the secret
itself is not shown. Only `[db.*] username` also takes a name written out.

Nothing is resolved by `kurama status`, by `--dry-run` or by shell
completion. No resolved value is written to a file, a log or an error
message.
## OAuth sources and `kurama api`

`kurama login <source>` runs the source's grant and stores the token in the
login keychain under the service `kurama-token`. Each grant works
differently:

- `authorization_code` opens the browser and waits up to 5 minutes for the
  redirect on `127.0.0.1` (with PKCE).
- `device_code` shows a code and polls until you approve it.
- `client_credentials` needs no person and works without a terminal.

A source whose `client_secret` is `keychain://<source>` asks for the client secret
before its grant, once, and keeps it when the grant worked. `--force` runs the grant
again and asks for a new client secret first; press Enter alone to keep the current one.
The question says which hosts get the secret, or which `issuer` names them.

A stored token is reused while it is valid, and refreshed when a refresh
token came with it, so `login` usually has nothing to do. Without a
terminal, a grant that needs a person stops with exit code 3 and
`hint: run \`kurama login <source>\` in a terminal`. A refresh asks for a new
login only when the server says that it refreshes this token no more;
`client_credentials` gets a new token by itself after any answer without one.
After any other answer the run stops and the stored token stays: with
`OAUTH_REJECTED` (exit code 4) and a hint when the server is busy (try again
later), does not accept the client secret, or refuses for another reason
(`kurama login <source> --force` gets a new token), and with `OAUTH_FAILED` (exit
code 1) when it does not answer as an authorization server does.

A stored token belongs to the configuration that got it: the `issuer` (or
`token_url`), `client_id`, `grant_type` and `scopes` of its `[auth.*]`
section. After one of them is edited, the stored token is neither sent nor
refreshed. A `client_credentials` source gets a new token on the next call;
the other grants ask for `kurama login <source>`. The old entry stays in the
keychain until the new token replaces it or `kurama logout <source>` removes
it.

`kurama api <API> <TARGET>` sends one request to `base_url` with the source's
bearer token. `TARGET` is a path (`/user`), a URL on the origin of
`base_url`, or `METHOD /path`. The token never goes to another host. `-X`,
`-H` and `-d` work like curl, and `-d` also takes `@file`, or `@-` for
stdin. `Accept` defaults to `application/json`, and so does `Content-Type`
when `-d` is given.

The response body goes to stdout. On a terminal, a JSON body is indented
for reading, keeping the values, key order and number notation the server
sent, and control characters in any answer are written out, such as `\u001b`.
In a pipe or a file you get the exact bytes, with nothing added (`--json` ends them with a newline).
`--json` prints the body as JSON, a text as a string, also of an HTTP error, and
errors as JSON.
`--include` (`-i`) prints `{"status", "headers", "body"}` instead of the body, and
implies `--json`. `--jq` runs a jq filter on the body, or on all three with
`--include`; the filter runs through [jaq](https://github.com/01mf02/jaq). Every command with
`--json` takes `--jq`, which implies it: each result is a line, a string raw,
and `@tsv` and `@csv` work. A body that is not JSON does not fit a filter, and an empty one has no result. A string with line breaks keeps them; `tojson` writes it on one line. A filter that does not parse is refused before
anything is sent, and a result that is no JSON, such as an object with a number as its
key, is an error, as in jq. So is a filter that recurses too deep or takes more
than 5 seconds: it runs in a process of its own, and the call it is for is reported and
recorded all the same.

A 401 on a bearer token fetches a new token and retries once. A status
outside 2xx is `error[API_HTTP_ERROR]` with exit code 4. With
`--json` or `--jq`, a failure of any command is
reported as one JSON error document on stderr instead of the `error[CODE]`
and `hint:` lines. It has the fields `code`, `category`, `exit_code`,
`message`, `hint`, `retry` and `next_actions`. What the API answered to a call that failed is on stdout with `--json` or
`--include`. Otherwise the hint says how to see it.

`--output PATH` (`-o`) writes a 2xx body to PATH, byte for byte, and leaves
stdout empty. The body goes to a temporary file in the same directory, which
is renamed over PATH only once the whole body is written. An HTTP error, a
timeout or a lost connection therefore leaves an existing file untouched.
PATH is replaced, not written through: a symlink or hard link there is not
followed, and the new file has mode 600. A read-only file or a directory at
PATH is refused before the request is sent. `--output -` means stdout.
Other rules:

- `--output PATH` with `--include` or `--jq` is refused (`API_ARGUMENT_INVALID`,
  exit 2), except in a dry run, which writes nothing and lists the write in
  its plan.
- The body is written as it arrives, so its size is only limited by
  `--max-bytes` or `max_response_bytes`, where you set one. `--timeout` is then
  the longest pause, not the whole download. A GraphQL answer is read first and
  has the limits of a printed one.
- A file that cannot be written is `error[API_OUTPUT_FAILED]` (exit 1).

`--pages N` fetches up to N pages instead of one. It follows the `Link`
header's `rel="next"`, or, with `--cursor PATH=PARAM`, takes the value at
PATH in the JSON body and sends it as the query parameter PARAM. The answer
is one JSON array: the items where each page is an array, otherwise the pages
themselves. `--jq` runs once, on that array: `length` counts the items, or the
pages where they are objects, whose items are `.[].items[]`. The last line on
stderr says which the list has and why paging stopped:

- `limit`: N pages were fetched. Continuation URLs are withheld and `pages.next` is null.
- `last`: a page named no next page.
- `no_next`: the first page named no next page. It is all there is, or the API pages
  in another way, which `--cursor` names.
- `repeated`: the next page is one already fetched. It was the last one, or the API
  does not read PARAM and its first page is there twice.
- `refused`: the next page is off the API's origin, or the `[agent]` rules
  refuse its path to an agent.

With `--json` / `--jq` that line is a JSON document. kurama does not read
flags such as `has_more`, so an API that keeps its cursor on the last page
costs one extra request. `--pages` takes a GET only and cannot be combined
with `--output`. A page that fails reports the same error a single request
would, prefixed with `page N:`; the pages before it are printed, and with `--include`
and no `--jq` the envelope of the answer that failed. One that is not
JSON is `API_PAGE_UNUSABLE` (exit 1). Together the
pages have the limit of one response, `max_response_bytes`.

`--dry-run` and `-v` show the method, origin, header count and body size.
Paths, queries, header values and payloads stay out of these diagnostics.
A dry run calls no credential source and sends no API request. It can still
load a public API description. `--dry-run --json` reports the auth mode,
description source and planned effects, with a redacted target and an
origin-only request URL. See [sharing diagnostics](SECURITY.md#sharing-diagnostics).

A response longer than `max_response_bytes` of the `[api.*]`, 256 MiB when it
is not set (no limit with `--output PATH`), ends the call with
`API_RESPONSE_TOO_LONG` (exit 1): nothing of it goes to stdout, and the file of
`--output` stays as it was. The API has carried the request out by then, so do
not repeat a write. `--max-bytes BYTES` sets another limit for one call. A body
that is printed is held in memory, and `--json`, `--jq` and `--pages` take
several times its size. An error status keeps its own code, `API_HTTP_ERROR`, with
nothing on stdout. The limit also covers a description fetched from a URL,
where a cached copy is used in its place with a warning.

The remaining options are `--timeout` (default 60 seconds), `-v` and `-k`.
Use HTTPS with a trusted certificate for APIs with `auth` (including an
implicit same-name source), `aws_profile` or a recognized credential header.
The same rule covers authenticated descriptions and every page. Plain HTTP
is allowed for these calls only on loopback, including `localhost`.
`-k` / `--insecure` is for anonymous calls only, and a description that such a
run fetches is not kept. Anonymous endpoints may
still use HTTP. `-v` also prints one line each time a secret is
read from its store, never the value, for example
`< secret read: ssm:GetParameter <id> (<region>)`,
`secretsmanager:GetSecretValue ...` or
`op item get <item> --vault <vault>`. A secret already read in the same
process prints nothing. `kurama token`, `env`, `exec` and `login` take the
same `-v` for the secrets of an `[auth.*]` source; `exec` prints the lines
before the command starts.

No token of an `[auth.*]` source touches a file. Parallel `kurama api` calls on
the same source share one refresh through a lock under `~/.cache/kurama/locks/`.

### AWS APIs (SigV4)

An `[api.*]` with `aws_profile` instead of `auth` is signed with SigV4. The
profile is resolved the same way as for `kurama env <profile>` (MFA session
cache, 1Password TOTP, AssumeRole). The request gets `Authorization`,
`x-amz-date` and `x-amz-security-token` headers and is sent once; a
rejection is reported as is, with exit code 4. This covers API Gateway with
IAM authorization, Lambda function URLs, OpenSearch, AppSync and any other
service endpoint. S3 and OpenSearch Serverless requests also get
`x-amz-content-sha256`.

The service name and region are taken from the first of these that has
them:

1. `--service` / `--region` on the command line.
2. `service` / `region` in the `[api.*]` profile.
3. The host: `<id>.execute-api.<region>.amazonaws.com`,
   `<id>.lambda-url.<region>.on.aws`, `<domain>.<region>.es.amazonaws.com`,
   `<service>.<region>.amazonaws.com`, and so on.
4. For the region only, the AWS profile's region.

Global `.amazonaws.com` endpoints use `us-east-1`. The common dualstack,
FIPS (`-fips`) and VPC endpoint forms are recognized. Other aliases and
signing names, including partition-global GovCloud aliases, need explicit
`service` / `region` settings. A custom domain needs `service`; its region
can still come from the AWS profile. If either is still missing, kurama
stops with `error[API_SIGNING_TARGET_REQUIRED]` (exit code 2) before any STS
call.

`--dry-run` uses placeholder keys. To see the resolved service and region,
read `auth` in `--dry-run --json`. The signature and session token stay private.

```bash
kurama api apigw-dev /items --jq '.[].id'
kurama api apigw-dev "POST /items" -d '{"name":"x"}'
kurama api custom-domain /items --service execute-api --region ap-northeast-1
```

## OpenAPI explorer

`openapi` under `[api.<name>]` points to the API's OpenAPI 3.0 / 3.1 or
Swagger 2.0 description. It is either a URL or a local JSON or YAML file
(an absolute path, or one starting with `~`). Local files are read again
on every use. YAML has the types of JSON there, as OpenAPI says: `NO` and `on`
are texts and no booleans, `0123` and `1_000` are texts and no numbers.

A URL is fetched through the API's HTTP client and cached under
`~/.cache/kurama/openapi/`. The cached copy is reused for one hour without
a request; set `[openapi] revalidate_after` to another number of seconds to
change that, or to `0` to revalidate on every use. Once the interval has
passed, kurama sends `ETag` / `Last-Modified` to check for updates, and a
304 starts the next interval. If the server is unreachable, the expired
copy is used with a warning. `--refresh-spec` always fetches again, alone
or together with `--ops`, `--describe` or a TARGET. `-v` says where the
description came from and when it was fetched.

With `openapi_auth = true`, the URL is fetched with the API's own bearer
token or SigV4 signature. It must then be on the origin of `base_url`, the
only host the credential goes to. The cached copy belongs to the settings it
was fetched with: the `[auth.*]` section as config.toml has it, or the name of
the AWS profile. Another source, or this one with another client or token
reference, fetches its own. kurama does not see a change behind those
settings, such as a new `role_arn` under the same profile name, another login,
or another 1Password account behind the same `op://` reference:
`--refresh-spec` fetches the copy again. A description fetched
without a credential has one copy for every section. The `headers` of the
section go to a description on the origin of `base_url` as well, since one of
them can name the version that is described, and each set of them has its own
copy. The cache holds the
document only, never a credential, and its files have mode 600.

<p align="center">
  <img src="docs/assets/kurama-explorer.png" alt="The OpenAPI explorer on the Swagger Petstore: nineteen operations on the left, getPetById selected, its request, scopes, parameters and response shape on the right" width="100%">
</p>

```bash
kurama api github                                # the explorer, on a terminal
kurama api github --ops issues                   # ID / METHOD / PATH / SUMMARY of matching operations
kurama api github --ops issues --json            # [{id, method, path, summary, tags, scopes, deprecated}]
kurama api github --ops issues --jq '.[].id'     # --jq works on the JSON listing and description
kurama api github issues/create --describe       # parameters, request/response shapes, scopes, example command
kurama api github issues/create --describe --json
kurama api github --schema                       # one JSON contract: options, full schemas, limitations
kurama api github issues/create --schema --jq '.operations[0].limitations'
kurama api github --skill                        # SKILL.md for this API, from the same contract
kurama api github issues/list-for-repo -P owner=o -P repo=r -P state=open --jq '.[].title'
kurama api github "POST /repos/{owner}/{repo}/issues" -P owner=o -P repo=r -d '{"title":"x"}'
kurama api github --refresh-spec
```

A description file opens without a configuration. In place of the API's name,
give a path: a value with a `/`, or one that ends in `.json`, `.yaml` or
`.yml`. A section with that name comes first.

```bash
kurama api ./openapi.yaml                        # the explorer, on a terminal
kurama api ./openapi.yaml --ops pets
kurama api ./openapi.yaml getPet -P petId=7
kurama api ./openapi.yaml getPet -P petId=7 --base-url http://localhost:8080
```

- The request goes to the first absolute `http` or `https` server URL of the
  description, or to `--base-url URL`. Without either, everything that reads the
  description works, and sending is refused with a hint (exit code 2).
- No configured credential or `[api.*]` header is sent, even when a section has
  the same base URL. Pass a header yourself with `-H`.
- The explorer keeps no history file for it. `h` lists what you sent until you
  quit.
- An agent's run can read the description. To send a request it needs an
  `[api.*]` section, and `--confirm` does not change that.
- `--skill` needs a section too, because the skill an agent gets has to name one.

A TARGET that is an `operationId`, or `METHOD /path/{param}` written with
the description's path template, is an operation call:

- `-P name=value` fills the path, query and header parameters wherever the
  description puts them.
- Values are checked against the parameter's type and enum, unless it takes one of
  several types. An integer of any length is sent as it is typed.
- A JSON object or list for a query parameter is written in the style the
  description names: `-P 'created={"gte":1}'` as `created[gte]=1` or `gte=1`,
  `-P 'tags=["a","b"]'` as `tags=a&tags=b`, the same as two `-P`. `--describe`
  shows the JSON to type.
- A name that is both in the path and in the query takes two `-P`, the one of
  the path first.
- A missing required parameter or body stops the call before anything is
  sent (exit code 2), and the missing names are listed.
- An unknown operation is reported with up to three candidates.
- The body (`-d`) is sent with the operation's media type. Where that is a form
  (`application/x-www-form-urlencoded`), a JSON object is sent as one:
  `-d '{"amount": 100}'` is `amount=100`, and `-d 'amount=100'` stays as it is. A multipart body
  needs its boundary: `-H 'Content-Type: multipart/form-data; boundary=x'`.

A `METHOD /path` the description does not know is still sent as a plain
request, as long as no `-P` is given.

A call with `--describe` or `--schema` added to it is not sent. It prints what the
description says about the operation. The description is loaded as for `--ops`, which
can take the API's credential. A bare path such as `/user` is the operation that the
call is for: the `GET` of the path, the method that `-X` names, or the `POST` with `-d`.

`--schema` prints one versioned JSON document for agents, about the operation
before it or, without one, about the whole API. It holds the
API's identity and description source, every option of `kurama api`, and
each operation with the full JSON Schemas of its parameters, request body
and response, patterns, ranges and lengths included. It also lists
`limitations`: a JSON pointer and a kind for every construct the normalizer
simplified, instead of dropping it silently.
Examples are a `oneOf` cut to its first branch, a cycle, an external
`$ref`, a media type whose schema is not read, and a `formData` parameter.
`--schema` loads the description like `--ops` and calls no operation.

`--skill` turns the same contract into an Agent Skill (`SKILL.md`). The
skill names the profile and its authentication, explains how to find,
preview and call an operation and how to read a failure, and lists the
options and the operations. Up to 25 operations are described in detail;
above that, each gets one line, up to 200. Save the output as `SKILL.md` in
`~/.claude/skills/<name>/`, where `<name>` is the `name:` line it prints
(`kurama-api-github` for `github`). A profile name that is not all
lowercase letters, digits and hyphens gets a hash appended. Regenerate the
skill when the description changes; the same description always gives the
same bytes.

The body skeleton that `--describe` prints, and that the explorer starts
from, holds only the required properties. Each is seeded with the
document's example, default or first enum value where it has one. Optional
properties are left out and named below the skeleton (`optional: labels,
reviewer.email`), so their example values are never sent by accident.

The response shape includes optional fields and names scalar types instead
of giving sample values. The response shown is the first of `200`, `201`,
any other 2xx, then `default`. Its media type is `application/json`, or
else the first one listed. A response without a schema has no shape.

Local references are followed up to six levels deep, fewer where a schema
would have more than 5000 parts. A cycle ends as an empty object, and `oneOf`
/ `anyOf` show their first branch only, or every value where the branches only
name values.
`formData` and `cookie` parameters, and `$ref`s that do not resolve, are not
supported: the operation says so, and a call to it is refused.

On the home screen, `Ctrl-K` (or `:`) opens a palette that searches by any
part of the name, its words in any order. It finds everything the list
has, what there is to connect (`connect aws`, `connect github`), requests from the explorer's
history, and operations of descriptions already on disk (a file, or the cached copy
of a URL; nothing is fetched). It also finds what the keys do: `console dev`,
`readonly dev`, `login github`, `open app.sqlite`, `readonly mode`. A name typed in
full comes first. An action of a row without its name is for the selected row. Enter
does it as its key would, and the key is shown at the end of the line. An operation
or a request opens the explorer on that form, and leaving it returns to the home
screen.

Before anything is typed, the palette lists what was used last: in this run,
in the explorer's history, and in the audit log when it records your own
calls (`[audit] enabled = true`). It writes nothing for this. It ranks at most
200 matches per keystroke, over at most 20000 candidates.

The explorer opens on a terminal. In it you can:

- search the operations (`/`);
- read the selected operation's parameters, scopes and documentation link
  (`o` opens the link);
- press Enter to open its form and type the values (Tab moves between
  fields, F1 shows help);
- press `e` or `Ctrl-E` on the body row to edit the body in `$EDITOR`;
- press Enter to send the request, through the same code path as the CLI;
- press `j` to run a jq filter on the result, and `h` to show the headers;
- press `c` (or `Ctrl-Y` in the form) to copy the `kurama api ...` command
  that repeats the call.

Anything the description could not represent is printed as `# warning:`
lines after the explorer exits. Every screen works at 80x24 and larger.

The explorer appends the operation and filtered parameter values to
`~/.local/state/kurama/history/<api>.jsonl` (mode 600 on creation).
`h` lists recent requests and favorites. `s` saves a named favorite.
Enter opens the form with the saved parameters and a fresh body template.
Opening a form sends nothing. History and favorites omit request and
response bodies. The parameter filter uses names such as `Authorization`,
`X-Api-Key`, `token` and `password`. Keep sensitive values out of other
parameters and favorite names.

To discard the entries of an API, close kurama and remove its JSONL file. This
also removes its favorites.

On a JSON result, `t` switches to a tree view. The arrow keys move, Right
and Left open and close a node (arrays and objects show their size), `y`
copies the selected node's jq path (`.items[3].name`), and `j` opens the jq
input with that path. The tree only walks the nodes that are open. It lists
at most 500 children per node and 2000 rows, and, like the jq preview, it is
off for a response over 1 MiB. Numbers are shown as parsed (`10.00` reads
`10.0`); the text view keeps the server's digits.

The search, parameter and jq inputs support Left/Right, Home/End
(`Ctrl-A/E`), Backspace/Delete, `Ctrl-U` (erase before the cursor) and
`Ctrl-W` (erase the previous word). Long input keeps the cursor in view,
including full-width text.

In the jq input, Tab completes field names from the actual response,
including nested objects and array items. Enter inserts the selected
candidate before the filter is applied. F1 opens runnable examples, and
Up/Down recalls the filters applied in this session when no choice list is
open. Esc closes one panel at a time. A live preview shows the first few
outputs or an inline error, using the same jq engine as the CLI. Responses
over 1 MiB and non-JSON responses get no preview, but Enter still applies
the filter. The copied CLI command includes the completed filter.

## File analysis

`kurama data` queries CSV, JSONL/NDJSON (gzip included) and Parquet files,
local or on S3, with an embedded DuckDB. It can inspect the schema, preview
rows, summarize columns, run read-only SQL including JOINs, and export
results to local CSV or Parquet. S3 access uses your existing AWS profile
and the same AssumeRole flow as the rest of kurama. You do not need to
install the DuckDB CLI or any DuckDB extension.

```bash
kurama data ./events.jsonl
kurama data 'https://my-bucket.s3.amazonaws.com/orders.parquet' --aws-profile ops
kurama data ./events.jsonl --query 'SELECT count(*) FROM events' --jq '.rows'
kurama data --from ./orders.csv --describe data --json
kurama data --from ./events.jsonl --query 'SELECT count(*) FROM data' --json
kurama data --from './orders/*.parquet' --query 'SELECT sum(amount) FROM data' --json
kurama data --from 's3://my-bucket/orders.parquet' --aws-profile ops --region ap-northeast-1 --preview data --json
kurama data --from ./orders.csv --query 'SELECT * FROM data' --export ./orders.parquet
kurama agent data --json
```

One file is the table `data`, and the same table under its own name:
`FROM events` for `events.jsonl`, `FROM "order.2026-08"` for
`order.2026-08.csv`. `--tables` lists both names. Several files, as with
`./orders/*.parquet`, are the table `data` only.

In the JSON a number is a number with every digit, however long, so `--jq`
compares it by value: `--jq '[.rows[] | select(.[1] > 500)]'`. A filter
compares a number with a fraction to about 15 digits: compare longer ones in
SQL. `NaN` and the infinities, which JSON has no number for, are strings. A list or a struct is
its JSON in a string; `fromjson` in a filter reads it.

S3 objects are read in the bucket's own region, which the AWS profile does
not have to name; `--region` pins it. AssumeRole still runs in the
profile's region.

Named `[data.*]` workspaces join several sources, and
`status --kind data --json` lists them without connecting. An input given
on the command line is previewed by default. With a single source,
`--describe`, `--preview` and `--summary` need no table name. `--jq`
prints a line for each result (`.rows[] | @tsv`) and keeps the exit code of a
failure.

Results have explicit row and byte limits, and a truncated result exits
with 1. On Parquet, `--describe` also shows the row groups, each column's
compressed size and whether it has min/max statistics, so you can spot a
heavy column before writing the query. The input byte limit only bounds
what an operation reads end to end, so reading the metadata of an object
larger than the limit is not refused.

An S3 read reports the requests it made and the bytes it transferred. On a
terminal, the elapsed seconds are shown while the engine runs, and a
timeout names the columns the query referenced. An export writes the full
result and refuses to overwrite an existing file.

Leading lines of a CSV that do not fit its columns, such as a title above the
header, are not read, and the result says how many there were:

```text
# 1 leading line of data not read: the rows that fit the columns start below. --header or --delimiter (header or delimiter in [data.*]) makes this an error.
```

`--json` has the number as `skipped_lines` of the source in `meta.sources`. For a
glob, the number is about the first file only. The note then says so, and that the
others may lose lines too.

DuckDB may also take `#` for the start of a comment: `a # b` is then read as `a `,
and a line that starts with `#` is gone. The result says so (`guessed_comment` of
the source in `meta.sources`):

```text
# "#" begins a comment in data: rows can be missing and values cut. --comment '' reads them; naming the character keeps it and ends this note (comment in [data.*]).
```

`--comment '#'` says that these are comments, and `--comment ''` that the file has
none. A line that is no row then fails the query.

`01/02/2024` is February 1st or January 2nd. DuckDB settles on one order by the
beginning of the file, mostly with the day first. When the dates there fit another
order too, the result says which one was taken (`guessed_date_format` or
`guessed_timestamp_format` of the source in `meta.sources`):

```text
# the dates of data are read as %d/%m/%Y, and could be in another order. --date-format, or --timestamp-format for one with a time, decides it and ends this note (date_format in [data.*]).
```

A path that is there is that file, also with `*`, `?` or `[` in it: `kurama data
'report[1].csv'`, which is the table `data` only. One that has a `\` as well is refused:
rename it. Any other path with `*`, `?` or `[` is a pattern, and so is an S3 URL: a key
with one of these characters is not read.

A SELECT that does not run says why, and where, before a row is read:

```text
error[DATA_INVALID]: no column "amout" here (line 1, column 8); the tables read have "id", "amount"; did you mean "amount"?
```

At most ten names are listed. An unknown table, which lists the tables, a syntax error and a statement that is not one SELECT each have
their own message. It repeats only names made of letters, digits, `_`, `-`, `.`
and spaces, so a URL in quotes never shows. The names of a CSV without a header are the
values of its first row, as `--describe` lists them.

On a terminal, `kurama data <WORKSPACE>` opens the data explorer, and so does
`--explore` after a path or an S3 URL:

```bash
kurama data lake                         # the sources of [data.lake]
kurama data ./orders.csv --explore       # one file, starting on its first rows
```

It works like the database explorer: Enter shows the columns of a source, `p`
its first rows, and `s` takes one read-only SELECT, which Enter runs. `/` finds
a column of a result by a part of its name and `n` goes to the next one. `v`
draws the rows on screen as a chart, then as a summary of each column, without
reading the source again. `y` copies a cell and `Y` a row. `c` copies the
`kurama data` command that prints what is shown. A statement that does not run
stays as you typed it, with the reason under it and the cursor where it is
wrong. `Esc` stops a scan. Every
request has the limits of the command line, and a result they cut says so.

On the home screen, Enter on a Data row opens the explorer. In the S3 explorer, `d`
shows the request that opens an object. See
[configuration, limits and verification](docs/development/data.md).

## S3 browsing

`kurama s3 <S3>` walks a bucket with the role of an `[s3.*]` connection:

- `--list` shows one level (common prefixes and objects), or, with
  `--recursive`, every key under the prefix.
- `--search TEXT` keeps the keys that contain TEXT (case-sensitive, not a
  pattern).
- `--buckets` lists the buckets.

Each run examines at most `--max-objects` entries and says whether it is
`complete`; `--cursor` continues where it stopped. Keys are read exactly as
written. `--head` reads one object's metadata, `--preview` a bounded range
of its content, and `--search-content` the lines that contain a text in the
objects under a prefix. Contents are never written to disk.

```toml
[s3.assets]
aws_profile = "dev"
bucket = "example-assets"
prefix = "reports/"
```

```bash
kurama s3 assets --list
kurama s3 assets s3://example-assets/reports/ --search invoice --json
kurama s3 assets                  # the S3 explorer, on a terminal
kurama s3 --aws-profile dev       # the same without an [s3.*] section
kurama agent s3 --json     # operations and default bounds, no config read
kurama status --kind s3 --json    # the [s3.*] connections, nothing reached
```

`--aws-profile PROFILE` stands for a section, so no configuration is needed:
the start is the bucket list, or the TARGET that follows. kurama never picks
the profile, and an agent's run needs a section.

On a terminal, `kurama s3 <S3>` with no operation opens the S3 explorer.
On the home screen, `s` on an AWS profile opens it with that profile,
and Enter on an S3 row with its section; the row
shows the MFA session of the connection's AWS profile. The explorer starts
from the buckets, or from the `[s3.*]` bucket and prefix, and lists one
level a page at a time. It previews the first 64 KiB of an object, and `n`
reads the next range.

- `/` filters the rows already listed.
- `b` goes to a bucket or prefix by its name. When the role may not list the
  buckets, the explorer asks for one.
- `s` searches every key under the prefix, and `g` searches the lines of
  the objects. Both start from a form that names the prefix and the bound,
  show results as they arrive, and stop at `Esc`, keeping what they found.
- `d` on a CSV, JSONL or Parquet object shows the `kurama data` request that
  opens it (the same `next_actions` that `--head --json` returns), and `y`
  copies its command. Nothing runs it.

The role is assumed before the screen opens, and again only when its
credentials have less than a minute left.
## Databases

`kurama db` reads a configured database, or a SQLite file given as a path.
You do not assemble a DSN, look up a password or build a `mysql` command line
by hand.

```bash
kurama db app --tables --json
kurama db app --describe public.orders
kurama db app --preview orders --columns id --columns status --max-rows 20
kurama db app --query 'SELECT status, count(*) FROM orders GROUP BY status' --jq '.rows'
kurama db app --query 'SELECT * FROM orders WHERE id = ?' --param 42 --json
kurama db ./fixtures/app.sqlite3 --preview orders
kurama db app                     # the database explorer, on a terminal
```

On a terminal, `kurama db <DB>` with no operation opens the database
explorer:

- The left pane lists the tables and views, a page at a time. `/` filters
  the ones already fetched.
- The right pane shows the columns (`Enter`), the first rows (`p`), or the
  result of one statement you type after `s` (or edit in `$EDITOR` with `e`).
- Results scroll cell by cell. `Enter` shows a cell in a box, whose last line
  says when the value goes on, and `y` / `Y` copies a whole cell or a row. `/`
  finds a column by a part of its name, and `n` goes to the next one.
- `v` draws the rows on screen as a chart: a number over a date is a line, a
  number per name is bars, and a text that repeats is counted per value. The
  selected column decides, and `←→` moves to the next one that has a chart; a
  number on its own and binary data have none. A second `v` sums up each column
  (NULLs, distinct values, minimum, maximum and spread), a third returns to the
  rows. Two values are distinct when they are shown differently, whatever the
  collation says. Text is ordered by its characters, and a SQLite column by what
  it stores. A column whose order is not known, such as intervals, arrays, an
  enum, or numbers and texts mixed in SQLite, has `-` for its minimum and
  maximum. Nothing is sent, and a chart of a cut result says how many rows it
  was drawn from.
- `c` copies the `kurama db` command that prints what is shown.

The secrets, the tunnel and the connection are opened once, before the
screen appears, and kept until it closes. Every request runs in its own
read-only transaction under `query_timeout_secs`. `Esc` stops a running
statement and keeps the SQL and the last result. Without a terminal, the same
call exits 2 (`DB_INVALID`).

<p align="center">
  <img src="docs/assets/kurama-db.png" alt="The database explorer on a SQLite file: three tables and views on the left, the preview of customers on the right, READ ONLY in the header" width="100%">
</p>

```toml
[db.app]
engine = "sqlite"
path = "/absolute/path/app.sqlite3"

[db.orders]
engine = "postgresql"          # or "mysql"
host = "db.internal.example.com"
database = "app"
username = "app_reader"
password = "op://Agent/<item-id>/password"   # a reference, never the password
tls = "verify-full"            # the default; "verify-ca" does not check the host

[db.managed]                   # the two fields of one RDS managed secret
engine = "postgresql"
host = "orders.abc123.ap-northeast-1.rds.amazonaws.com"
database = "app"
username = "aws-secrets://dev/rds!cluster-abc123#username"
password = "aws-secrets://dev/rds!cluster-abc123#password"

[db.orders-dev]
engine = "mysql"
host = "rds.internal.example.com"
database = "app"
username = "op://Agent/<item-id>/username"
password = "op://Agent/<item-id>/password"
allow_write = false

[db.orders-dev.tunnel]            # reached only through a bastion
kind = "ssm"
aws_profile = "dev"
instance_name = "orders-bastion"

[db.ledger]                    # RDS, Aurora or Aurora DSQL with IAM authentication
engine = "postgresql"
host = "<cluster-id>.dsql.ap-northeast-1.on.aws"
database = "postgres"
username = "admin"

[db.ledger.iam]                # in place of password
aws_profile = "dev"
```

A read cannot write, and it cannot turn into two statements. A SQLite file
is opened read-only, and SQLite counts the statements before any of them
runs, so `SELECT 1; DROP TABLE t` never executes. A server runs the statement
in a read-only transaction. Parameters are bound, so a value is never read as
SQL. In the JSON a number is a number with all the digits of the database, so
`--jq` compares it by value; a boolean of PostgreSQL is `true` or `false`, and
any other value is a string or `null`. A table
that a SQLite file does not have is answered with the tables it has. `--schemas` and `--tables` return pages
(`--limit`, plus a cursor for the next page). `--query` is bounded by rows and
bytes, and says when it stopped. On a timeout, kurama cancels the statement
from a second connection instead of just hanging up. A server that went silent
does not hold the run: it ends `connect_timeout_secs` after the cancel, or at a
second Ctrl-C.

A database that only a bastion can reach is tunnelled through AWS Systems
Manager (SSM). kurama finds the bastion by its `Name` tag (or takes its
`instance_id`) and refuses one whose SSM agent is not online. It runs the
Session Manager plugin with the session token in the environment, not on the
command line, and ends the session and the plugin however the call finishes.
The connection goes to a local port, and the server's certificate still has to
carry the configured `host`, as on a direct connection. When it does not (a
CNAME, an alias, an IP address), kurama stops before it sends a user name and
names the host it expected. Set `host` to a name the certificate carries. If
you know the server under another name, `tls = "verify-ca"` skips the name: a
certificate for any host then passes when a trusted authority signed it. The
public web authorities are always trusted, and `ca_file` adds to them. Only the
section decides all this: `PGHOSTADDR`, `PGSSLROOTCERT` and the other variables
of `psql` change nothing here, and a command of `kurama exec` still gets them.

A user that authenticates with IAM needs no stored password.
`[db.<name>.iam]` names an AWS profile, and that profile's role signs a
token valid for fifteen minutes, which RDS, Aurora and Aurora DSQL accept as
the password. The token is made locally and is sent only to the database. The
role needs `rds-db:connect` on the database user (RDS, Aurora) or
`dsql:DbConnect` / `dsql:DbConnectAdmin` (Aurora DSQL). Without that
permission, the database refuses the login, not AWS.

Writing uses `--execute`, and two checks refuse it before a connection is
opened: the section needs `allow_write = true`, and the call needs
`--rollback` or `--commit`. Nothing prompts. `--rollback` runs every
statement and keeps nothing, so you can measure a change before you make it.
A statement that would end the transaction itself, such as `COMMIT`, is
refused, and with `--rollback` so is one that MySQL commits by itself, such as
`CREATE TABLE`.
`--max-affected-rows` rolls back a statement that changes more rows than
intended, before the commit rather than after it.
The JSON on stdout says what the change left behind, also when it failed:
`meta.transaction.outcome` is `committed`, `rolled_back`, `not_committed` (the
change was not committed, but the database did not confirm the rollback) or
`unknown` (the COMMIT was sent, and the connection ended before its outcome came).
See [the guards, the bounds and what is unverified](docs/development/database.md).

## MFA Session Cache

On macOS, kurama stores `GetSessionToken` credentials in the login keychain
under the service `kurama-session`, keyed by the MFA device ARN. Every
profile that uses that device reuses the session for its `AssumeRole` calls,
with no further TOTP lookup. A session lasts 12 hours by default, and one
with a minute or less remaining is refreshed. Only the final role
credentials reach the JSON output or the shell export script.

A device belongs to an IAM user, and AWS gives a role no MFA session. So where a
role signs for a profile with an `mfa_serial`, as its `source_profile` is an SSO
profile or a role without an access key, kurama stops before it reads the cache and
names the setting: remove the `mfa_serial`, or name a profile with the user's access
key. A session is not used either where the AWS files and 1Password have no keys for
the profile. Temporary keys that another tool wrote to an AWS file are not told from
a user's: AWS gives them no new session, but a cached one is still used.

The code for a new session comes from the 1Password item. When no item holds
it, a command run in a terminal asks for it:

```text
$ kurama exec dev -- aws s3 ls
MFA code for arn:aws:iam::123456789012:mfa/me: 123 456
```

The question is on stderr and only that line is read, so
`eval "$(kurama env dev)"` works and the command `exec` starts gets the rest
of stdin. An empty line or `Ctrl-C` ends the run. The AWS keys are read first,
and a run that cannot get them (an item holds them and `op` is not installed)
ends without asking. `kurama api` asks for a request on the command line; its
explorer opens without the role. Nothing is asked when stdin or stderr is not a
terminal, in an agent's run, or once an explorer was opened:
the request ends with `MFA_TOKEN_UNAVAILABLE` (exit code 3).

```bash
# Get the session up front, for example before starting an agent that runs
# `kurama exec` without a terminal. Nothing is requested while it is valid.
kurama login ops

# Remove cached sessions for every distinct MFA device in the AWS profiles.
# This also works when session_cache.enabled is false.
kurama logout --all
```

`kurama logout --all` also removes local OAuth tokens for configured
OAuth sources. With the zsh integration, use `kurama unset` in each shell
that received credentials. Logging out leaves existing exports and running
children unchanged. For one command, prefer `kurama exec` with a role
limited to the task. The child receives the credentials, so use a trusted
command.

<details>
<summary><strong>Cache behavior, lifetime, and retries</strong></summary>

Set `[aws.session_cache] enabled = false` to call AssumeRole with MFA
directly every time; `kurama login` then has nothing to keep and refuses. A
missing entry or a keychain error gets a fresh MFA session, and a failed cache
write does not stop the role assumption. On Linux, sessions are cached only with
`KURAMA_SESSION_STORE` ([Requirements](#requirements)).

A cached session that STS rejects is refreshed once. When AWS denies the role to
it, a new session is tried once too, as a role may ask for a recent one; the
cached one stays for other roles until a new one replaces it, and without a
code the error is the denial. If STS rejects a code from 1Password on either path, kurama
waits for the next 30-second window (plus one second of slack), fetches a new
code and retries once. Commands started together read the same code, which AWS
takes once: the others read the cache again after the wait and use the session
the first one stored (`kurama login --force` does not). A code you typed is
asked for again at once, and the question says that AWS did not accept it, up to
three codes in all; AWS takes each code only once, so wait for one you have not
used. Cache-hit and wait messages go to stderr, so JSON on stdout stays clean.

Cached credentials are MFA-authenticated IAM user credentials, so they can
assume any role that user can. Their lifetime is separate from the role
session duration. Clearing the keychain entry removes only the local copy;
it does not revoke sessions AWS has already issued.

</details>

<details>
<summary><strong>Keychain prompts and unattended use</strong></summary>

macOS asks for keychain access the first time a binary reads an entry.
Choose **Always Allow**. Refusing is safe for sessions and tokens: there the keychain
is only a cache, and kurama fetches again what it cannot read. A key you pasted is
no cache. A run that cannot read it stops with `SECRET_UNAVAILABLE` (exit code 3)
and never replaces it: allow kurama in a terminal, or paste a new key with
`kurama login <source> --force`. A release binary is
ad-hoc signed, so each upgrade asks once more per entry. A build from source
installed with `cargo xtask install-signed` is signed with a local
code-signing identity instead, and
[the setup guide](docs/development/setup.md#keychain-prompts) has the
one-time certificate steps. `cargo install` replaces that signature.

Headless runs turn off keychain interaction while reading the cache. A
locked keychain, or an entry that needs approval, then returns an error
instead of waiting on a dialog. Before unattended use, unlock the keychain
and authorize the binary interactively. The keychain adapter reads and writes
generic passwords in the login keychain through Keychain Services.

</details>

## STS through a proxy

An IAM policy can deny the source keys every action unless the request
comes from an allowed IP address (`aws:SourceIp`). Name a proxy that leaves
from that address, and every STS request kurama itself sends goes through
it:

```toml
[aws]
sts_proxy = "socks5h://proxy.example.com:1080"   # or "http://127.0.0.1:8118"
```

- Which requests: GetSessionToken, and AssumeRole signed with either the
  long-term keys or the MFA session. What the role credentials do afterwards
  is not restricted by such a policy, and kurama sends nothing else through
  the proxy: S3, Systems Manager, Secrets Manager, console federation, OAuth,
  `[api.*]`, 1Password and databases connect as before, and the command
  `kurama exec` starts gets no proxy variable.
- Not the requests of the AWS SDK: it assumes the role of a profile with a
  `web_identity_token_file` or a `credential_source` itself, and a role that only
  `~/.aws/credentials` names, from this machine's own address, so a trust policy that allows only the proxy's address
  refuses it. IAM Identity Center is asked for the role of an SSO profile
  directly too.
- Schemes: `http://` and `https://` name an HTTP proxy, which kurama asks to
  CONNECT. `socks5h://` names a SOCKS5 proxy that resolves the STS host name
  itself; `socks5://` one that is handed the address kurama resolved. A SOCKS
  URL without a port uses 1080. Proxy host names accept percent encoding
  and internationalized names (IDNA) across all four schemes.
- The value is checked when config.toml is read: a URL of a host and an
  optional port, with nothing after the port but an optional trailing `/`,
  and no user name or password, because no secret belongs in the file and
  kurama sends no proxy credentials. Any other value, including a host name
  that is not an address such as an unfilled `{host}` placeholder, is
  `CONFIG_INVALID` (exit 2) naming its line, and `kurama config check`
  lists it. The value is not dialed until STS is called.
- A proxy kurama cannot reach fails the run as `STS_SERVICE_ERROR` (exit 1),
  with a message naming `[aws] sts_proxy` and the proxy.
- Without the key, STS is called as before. kurama does not fill it in from
  `HTTPS_PROXY` or `ALL_PROXY`.

## The Kurama vision

<p align="center">
  <img src="docs/assets/kurama-logo.png" alt="Kurama logo: a white fox, mountains, a red sun and a torii gate" width="220">
</p>

**Kurama (鞍馬)** takes its name from the mountain north of Kyoto. The command is lowercase, `kurama`.

Our goal is to let developers check the target account and operation, then give an agent just the evidence it needs to investigate a problem. See [Usage](#usage) for what ships today and the [vision](VISION.md), [principles](PRINCIPLES.md), and [roadmap](ROADMAP.md) for what we want to try next.

## Development

<p align="center">
  <a href="https://github.com/ynishimura/kurama/actions/workflows/pr.yml"><img src="https://img.shields.io/github/actions/workflow/status/ynishimura/kurama/pr.yml?branch=main&amp;label=PR%20checks&amp;style=flat-square&amp;logo=githubactions&amp;logoColor=38a1db&amp;labelColor=222d3d&amp;color=384557" alt="PR checks on main"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/ynishimura/kurama"><img src="https://img.shields.io/ossf-scorecard/github.com/ynishimura/kurama?label=OpenSSF%20Scorecard&amp;style=flat-square&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Scorecard"></a>
  <a href="https://www.bestpractices.dev/projects/15111"><img src="https://img.shields.io/cii/level/15111?style=flat-square&amp;label=OpenSSF%20Best%20Practices&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Best Practices: passing"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.95.0%2B-384557?style=flat-square&amp;logo=rust&amp;logoColor=38a1db&amp;labelColor=222d3d" alt="Rust 1.95.0 or newer"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-384557?style=flat-square&amp;labelColor=222d3d" alt="License: MIT"></a>
</p>

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) walks you from
a clone to a pull request, and [SECURITY.md](SECURITY.md) explains how to
report a vulnerability privately. User-visible changes are listed in
[CHANGELOG.md](CHANGELOG.md). What a build ships, and under which licenses,
is in [docs/development/licenses.md](docs/development/licenses.md). How a
release is built, signed and published is in
[docs/development/releasing.md](docs/development/releasing.md).

[docs/development/setup.md](docs/development/setup.md) covers the
development workflow: building, testing, trying a development build in your
shell, and keychain prompts. Architecture notes are in
[docs/development/fp-architecture.md](docs/development/fp-architecture.md).

After cloning, run `mise trust` and `mise run setup` once to install the
development tools and Git hooks. Before each push, Lefthook runs
`cargo xtask branch-check --quick` (`cargo xtask check` on `main`) and
blocks the push if a check fails. Without `--quick` it runs the scenarios of
your change too: do that before a pull request. On GitHub, every pull request runs
formatting, clippy, the unit tests, the architecture rules and a few scenarios
on Ubuntu, all required before a merge; the full gate runs on manual dispatch,
where you choose Ubuntu, macOS or both, and optionally coverage. See the
[setup guide](docs/development/setup.md#local-checks-before-push) for
details.

```bash
cargo xtask doctor          # toolchain and fake environment are ready
cargo xtask map             # where each feature lives and how it is verified
cargo xtask conflicts 12 34 # whether issues 12 and 34 can be implemented at the same time
cargo test --features test-fakes # unit, integration, architecture and scenario tests
cargo xtask verify all      # run the binary against fake STS, OAuth, API and 1Password
cargo xtask tui-check       # TUI: render snapshots, PTY scenarios, screen artifacts
cargo xtask check           # the gate: fmt, clippy -D warnings, every test; then caps target/ at 12GB
mise run sweep              # drop incremental caches, then the oldest artifacts, until target/ is under 12GB
```

The interactive TUI uses the same TEA runtime and AssumeRole executor as the
non-interactive profile commands. Its screens are verified in two ways.
Every state is rendered at 80x24, 100x30, 120x40 and 160x50 and compared
with `tests/tui_snapshots/`. The `tui_*` scenarios drive the real binary on a
pseudo-terminal and write `screen.txt`, `screen.ansi` and `screen.png` under
`target/agent/tui/`. See
[docs/development/tui-testing.md](docs/development/tui-testing.md).

The screenshots and GIFs in this README are recorded with
[VHS](https://github.com/charmbracelet/vhs) (0.12.1 or newer; 0.12.0 writes
no file). They run in a sandbox of made-up profiles, so they show no real
account. To re-record one, run `docs/assets/demo/setup.sh`, then
`vhs docs/assets/demo/<name>.tape` from the repository root, where `<name>`
is `tui`, `explorer` or `first-run`.

### Contributing with an AI agent

[AGENTS.md](AGENTS.md) is the entry point for coding agents (Claude Code,
Codex, Cursor and others). It covers the commands above, the layer rules,
the invariants and the definition of done. `.agent/features/` maps every
feature to its files, tests and runtime scenarios, and `cargo xtask verify`
produces the verification report that goes into a pull request.

## License

MIT License. See the [LICENSE](LICENSE) file for details.

## Acknowledgments

- Inspired by [awsume](https://awsu.me/)
- Built with [Ratatui](https://github.com/ratatui-org/ratatui) for the TUI
- Uses [AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust)

<p align="center">
  <sub>Inspired by Kyoto. Built for the terminal.</sub>
</p>
