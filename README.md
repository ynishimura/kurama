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
```

<a href="https://ynishimura.github.io/kurama/#watch">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/kurama-still.webp">
    <img src="docs/assets/kurama-tour.webp" width="100%" alt="Recorded kurama screens: an agent lists GitHub issues and queries a CSV file, closes an issue after the person agreed, and is refused the deletion of the repository; then the GitHub API is searched and called, and a CSV file is queried with SQL and shown as a bar chart.">
  </picture>
</a>

*Recorded from kurama itself with made-up accounts and data. [Step through it yourself](https://ynishimura.github.io/kurama/#watch).*

## Why use it

- **With `kurama api` and `kurama db`, the agent does not get the key.** Kurama reads the
  key, sends the request and returns only the response. `kurama exec`, for tools such as
  the AWS CLI, passes credentials to the command it starts, as `aws-vault exec` and
  `op run` do.
- **A write needs your Touch ID.** macOS shows what the agent is about to send, and it runs
  only if you agree with your finger or your password. If you allow all `gh` commands in
  Claude Code, writes run without a question. If you allow all `kurama` commands, you are
  still asked for each write.
- **One CLI covers many services**, from GitHub and Slack to PostgreSQL and files on S3.
  `kurama audit` shows what the agent called.

Kurama runs on your machine. It has no server of its own and sends no usage data.

## Getting started

**1. Call an API.** The first call shows where to create a GitHub token and asks for it.
On macOS the token is saved in your login keychain. If it is in 1Password or AWS already,
put a [reference](docs/guide/configuration.md#secret-references) such as
`op://Private/GitHub/token` in the config instead. Do that on Linux too, because an agent
can't read a desktop keyring.

```sh
kurama api github /user
```

To connect another service, run `kurama` and choose it from the list. The profiles in
`~/.aws/config` are in the list already.

> [!IMPORTANT]
> Pressing Enter on an AWS role in that list switches your shell to the role, as
> `kurama env` does. Before you use either, add `eval "$(kurama init zsh)"` to
> `~/.zshrc`, or for Bash, `eval "$(kurama init bash)"` to `~/.bashrc`. Without it, the
> shell does not switch, and the credentials are printed on the screen.

**2. Teach your agent.** This adds a skill to Claude Code. For Codex, add a line to
`AGENTS.md`: "Before using kurama, run `kurama agent` and read the guide it prints."

```sh
kurama agent install
```

**3. Ask it something**, such as "List the GitHub issues assigned to me."

## What you can do

| You want to | Run |
| --- | --- |
| See everything you can use, and whether it is ready | [`kurama`](docs/guide/tui.md) |
| Call an API and print one field of the response | [`kurama api github /user --jq .login`](docs/guide/api.md) |
| Search the operations of an API and fill in a form | [`kurama api github`](docs/guide/openapi.md) |
| Run a command as an AWS role | [`kurama exec dev -- aws s3 ls`](docs/guide/usage.md) |
| Switch the AWS role of this shell | [`kurama env dev`](docs/guide/install.md) |
| Open the AWS console as a role | [`kurama console dev`](docs/guide/usage.md#the-aws-console) |
| Query a CSV, JSONL or Parquet file with SQL, also on S3 | [`kurama data orders.csv --query 'SELECT count(*) FROM orders'`](docs/guide/data.md) |
| Look into PostgreSQL, MySQL, Aurora DSQL or SQLite | [`kurama db app`](docs/guide/databases.md) |
| See what your agent did | [`kurama audit --watch`](docs/guide/agents.md#audit-log-kurama-audit) |

`dev` is an AWS profile and `app` a database in your configuration.

**Ready to connect:** GitHub, Google Sheets, Docs and Drive, Slack, Linear, Jira, Zendesk,
Backlog, Contentful, OpenAI, ElevenLabs and Fireworks. Another API that takes a key,
OAuth 2.0 or an AWS signature needs [a few lines of config](docs/guide/configuration.md).

## What an agent may do

<p align="center">
  <img src="docs/assets/kurama-request.webp" alt="The agent runs kurama api github /user --jq .login and gets akari. Kurama, on your machine, checks the limits for agents, reads the key, sends the request with it, filters the response and logs the call. GitHub gets the request with the token." width="100%">
</p>

Kurama recognizes Claude Code and Codex and limits what they run. You do not have to set
anything up.

| Command | Without asking you | After you agree with Touch ID |
| --- | --- | --- |
| `kurama api` | GET and HEAD | Other methods |
| `kurama db` | Reads | Writes, if the config allows them for this database |
| `kurama exec`, `kurama env` with a role you assume (AssumeRole) | Read-only access | The full permissions of the role |
| `kurama exec`, `kurama env` with an SSO profile or an IAM user | Nothing, because they can't be made read-only | Their full permissions |
| `kurama console` | Read-only access, with `--readonly` | The full permissions of the role |

For the right-hand column, macOS shows what the agent wants to do and asks for Touch ID or
your login password. The agent can't answer for you, and one yes is for one call. If you
say no, don't answer within 60 seconds, or aren't at the Mac (a locked screen, SSH), the
call is refused. On Linux and through the MCP server it is always refused.

The question can't stop a program that sets out to get around Kurama: it runs as you, so it
can edit Kurama's configuration file, point Kurama at another one or hide that it is an
agent. **If an agent must never do
something, give it a token or role without that permission.**

Three commands hand over credentials, so an agent that runs them can read them:
`kurama exec` (to a command), `kurama env` (to the shell) and `kurama token` (prints a
token). They work with API tokens too, as in `kurama exec github -- <command>`, and the
token keeps all its permissions. `env` and `token` don't show an agent a key you pasted
into Kurama.

GraphQL APIs such as Linear use POST for reads and writes alike, so you are asked each
time. You can
[allow POST in the config](docs/guide/agents.md#guardrails-for-agents-agent), but then
writes run without a question too.

[Coding agents](docs/guide/agents.md) lists every rule and how to change it, and covers
agents other than Claude Code and Codex. An assistant outside the terminal can use the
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
