<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/"><img src="docs/assets/kurama-cover.webp" alt="Kurama 鞍馬: let your agent call APIs without giving it your keys. A white fox on a mountain ridge under a red moon." width="100%"></a>
</h1>

<p align="center">
  A CLI for calling APIs, using AWS roles, and querying databases and files,<br>
  from your terminal or from Claude Code and Codex.<br>
  It handles authentication, so you never paste a key into a chat or a config file.
</p>

<p align="center">
  <a href="https://github.com/ynishimura/kurama/releases/latest"><img src="https://img.shields.io/github/v/release/ynishimura/kurama?style=flat-square&amp;labelColor=222d3d&amp;color=ff603b" alt="Latest release"></a>
  <a href="docs/guide/install.md#requirements"><img src="https://img.shields.io/badge/macOS%20%7C%20Linux-384557?style=flat-square" alt="For macOS and Linux"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-384557?style=flat-square&amp;labelColor=222d3d" alt="License: MIT"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/ynishimura/kurama"><img src="https://img.shields.io/ossf-scorecard/github.com/ynishimura/kurama?label=OpenSSF%20Scorecard&amp;style=flat-square&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Scorecard"></a>
</p>

<p align="center">
  <a href="README.ja.md">日本語</a> ·
  <a href="https://ynishimura.github.io/kurama/#watch">Try the screens</a> ·
  <a href="docs/guide/README.md">Guide</a> ·
  <a href="https://ynishimura.github.io/kurama/commands.html">Commands</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

```sh
brew install ynishimura/tap/kurama
kurama
```

<a href="https://ynishimura.github.io/kurama/#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.webp">
    <img src="docs/assets/kurama-tour.webp" width="100%" alt="Recorded kurama screens: an agent lists GitHub issues and queries a CSV file, is refused when it closes an issue, and closes it after approval; then the GitHub API is searched and called, and a CSV file is queried with SQL and shown as a bar chart.">
  </picture>
</a>

*Recorded from kurama itself with made-up accounts and data. [Step through it yourself](https://ynishimura.github.io/kurama/#watch).*

## What you can do

| You want to | Run | More |
| --- | --- | --- |
| See everything you can use, and whether it is ready | `kurama` | [Terminal UI](docs/guide/tui.md) |
| Run a command as an AWS role | `kurama exec dev -- aws s3 ls` | [Commands](docs/guide/usage.md) |
| Switch the role of this shell | `kurama env dev` | [Shell setup](docs/guide/install.md) |
| Open the AWS console as a role | `kurama console dev` | [The AWS console](docs/guide/usage.md#the-aws-console) |
| Call an API and print one field of the response | `kurama api github /user --jq .login` | [APIs and OAuth](docs/guide/api.md) |
| Search the operations of an API, fill in a form and send it | `kurama api github` | [OpenAPI explorer](docs/guide/openapi.md) |
| Query CSV, JSONL or Parquet files with SQL, locally or on S3 | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [Files and S3](docs/guide/data.md) |
| Look into PostgreSQL, MySQL, Aurora DSQL or SQLite | `kurama db app` | [Databases](docs/guide/databases.md) |
| See what your agent did | `kurama audit --watch` | [Audit log](docs/guide/agents.md#audit-log-kurama-audit) |

`dev` and `app` stand for names from your own configuration. The profiles in
`~/.aws/config` are listed as they are. `kurama status` lists the names you can use, and
`kurama status --kind db` the databases.

GitHub, Google Sheets, Docs and Drive, Slack, Linear, Jira, Zendesk, Backlog, Contentful,
OpenAI, ElevenLabs and Fireworks are preconfigured. Any other API that accepts a key,
OAuth 2.0 or AWS request signing takes a few lines of config. With an OpenAPI description
or GraphQL, you can also browse its operations.

## How it differs from aws-vault and op run

`aws-vault exec` and `op run` pass credentials to the command they start, in its
environment. `kurama exec` does that too. `kurama api` and `kurama db` send the request
themselves and return only the response, so the agent that runs them does not get the
key. Even where a CLI such as `gh` exists, Kurama holds back an agent's writes and logs
its calls.

Kurama is a CLI on your machine, without a server of its own. It connects only to the
services you use, their sign-in pages, and the sites that host their API descriptions. It
sends no usage data.

## Getting started

**1. Connect a service.** Run `kurama`, choose AWS or another service and press Enter. It
shows what it will write to the config file before it writes it. Do step 2 before you
press Enter on an AWS role. You can also start with a call; Kurama asks for the token:

```sh
kurama api github /user
```

On macOS the token is saved in your login keychain. If it is already in 1Password, AWS
Secrets Manager or Parameter Store, use a
[reference](docs/guide/configuration.md#secret-references) such as
`op://Private/GitHub/token` instead.

On Linux, use a reference too: an agent cannot read a
[desktop keyring](docs/guide/install.md#requirements).

**2. Set up your shell, if you switch AWS roles in it.** Add this line to `~/.zshrc`
(for Bash, `kurama init bash` to `~/.bashrc`). Without it, `kurama env` and pressing
Enter on a role print the credentials on the screen.

```sh
eval "$(kurama init zsh)"
```

**3. Teach your agent.** This adds a skill for Kurama to Claude Code, and one for each
connected API that has an OpenAPI description:

```sh
kurama agent install
```

For Codex or another agent, add a line to its `AGENTS.md` telling it to run
`kurama agent` first.

**4. Ask.** For example, "List the GitHub issues assigned to me" or "How many orders in
orders.csv shipped in August?"

To try Kurama without an account, query a CSV file on your machine:
`kurama data orders.csv --query 'SELECT * FROM orders LIMIT 5'`.

## Limits when an agent runs kurama

<p align="center">
  <img src="docs/assets/kurama-request.webp" alt="The agent runs kurama api github /user --jq .login and gets akari. Kurama, on your machine, checks the limits for agents, reads the key, sends the request with it, filters the response and logs the call. GitHub gets the request with the token." width="100%">
</p>

When Claude Code or Codex runs `kurama`, these limits apply automatically. For another
agent, set `KURAMA_AGENT=1` in its settings; without it, Kurama treats the agent as a
person.

- **`kurama api` refuses anything but GET and HEAD**, and tells the agent to ask you. If
  you say yes in the chat, the agent runs it again with `--confirm`. A GraphQL query is a
  POST too, so an API such as Linear has to be
  [allowed in the config](docs/guide/agents.md#guardrails-for-agents-agent).
- **`kurama exec` limits an AWS role to read-only** with the `ReadOnlyAccess` policy. SSO
  (IAM Identity Center) profiles and IAM users can't be limited, so they are refused; if
  you allow the call, it runs with their full permissions.
- **`kurama db` is read-only.** A write needs `allow_write = true` in the config, and
  `--confirm` on each call.
- **If it needs you, it stops** with exit code 3 and shows the command to run.
- **Every call is logged** for `api`, `exec`, `env`, `token`, `db`, `data` and `s3`,
  without secrets, headers or bodies. See it with `kurama audit --watch`.

These limits catch mistakes. They can't stop an agent that sets out to bypass them.
**If an agent must never do something, give it a token or role without that permission.**

- It is the agent itself that adds `--confirm`.
- `kurama exec`, `env` and `token` hand out credentials, and an agent that runs them can
  read them. Only a key you pasted in is never shown to it by `env` and `token`.
- A response can contain sensitive data. Select the fields you need with `--jq`.

An assistant that does not run in a terminal can use the same APIs and data through the
[MCP server](docs/guide/mcp.md).

## Guide

| Page | What is in it |
| --- | --- |
| [Install](docs/guide/install.md) | Homebrew, the installer script, a build from source, shell setup, Linux, updating |
| [Commands](docs/guide/usage.md) | Shell, AWS, API and configuration commands by example, exit codes |
| [Terminal UI](docs/guide/tui.md) | The home screen, connecting AWS and providers, keyboard shortcuts |
| [Configuration](docs/guide/configuration.md) | `config.toml`, and where secrets come from |
| [AWS sessions](docs/guide/aws.md) | MFA, how long a session lasts, a proxy for STS |
| [APIs and OAuth](docs/guide/api.md) · [OpenAPI explorer](docs/guide/openapi.md) | Sources of tokens, requests, SigV4, operations |
| [Files and S3](docs/guide/data.md) · [Databases](docs/guide/databases.md) | SQL on files and buckets, database connections |
| [Coding agents](docs/guide/agents.md) · [MCP server](docs/guide/mcp.md) | Skills, limits, the audit log, remote clients |

`kurama agent` prints the agent guide for your installed version. It works offline.

## Development

<p align="center">
  <a href="https://github.com/ynishimura/kurama/actions/workflows/pr.yml"><img src="https://img.shields.io/github/actions/workflow/status/ynishimura/kurama/pr.yml?branch=main&amp;label=PR%20checks&amp;style=flat-square&amp;logo=githubactions&amp;logoColor=38a1db&amp;labelColor=222d3d&amp;color=384557" alt="PR checks on main"></a>
  <a href="https://www.bestpractices.dev/projects/15111"><img src="https://img.shields.io/cii/level/15111?style=flat-square&amp;label=OpenSSF%20Best%20Practices&amp;labelColor=222d3d&amp;color=384557" alt="OpenSSF Best Practices: passing"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Rust-1.95.0%2B-384557?style=flat-square&amp;logo=rust&amp;logoColor=38a1db&amp;labelColor=222d3d" alt="Rust 1.95.0 or newer"></a>
</p>

```sh
mise trust && mise run setup      # tools and Git hooks, once
cargo xtask map                   # where each feature lives and how it is verified
cargo xtask branch-check          # the gate before a pull request
```

[CONTRIBUTING.md](CONTRIBUTING.md) walks you from a clone to a pull request, and the
[setup guide](docs/development/setup.md) covers builds, tests and keychain prompts.
Coding agents start at [AGENTS.md](AGENTS.md). Report a vulnerability privately, as
[SECURITY.md](SECURITY.md) says. Where Kurama is going is in its [vision](VISION.md),
[principles](PRINCIPLES.md) and [roadmap](ROADMAP.md).

## Name and license

**Kurama (鞍馬)** is the mountain north of Kyoto. The command is lowercase, `kurama`.
It is under the [MIT License](LICENSE); what a build ships, and under which licenses, is
in [licenses.md](docs/development/licenses.md). It was inspired by
[awsume](https://awsu.me/) and is built with [Ratatui](https://github.com/ratatui/ratatui),
[DuckDB](https://duckdb.org) and the [AWS SDK for Rust](https://github.com/awslabs/aws-sdk-rust).
