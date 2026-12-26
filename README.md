<h1 align="center">
  <a href="https://ynishimura.github.io/kurama/"><img src="docs/assets/kurama-cover.webp" alt="Kurama 鞍馬: give your agent access, not your keys. A white fox on a mountain ridge under a red moon." width="100%"></a>
</h1>

<p align="center">
  <strong>One command for AWS roles, APIs, databases and files, for you and your coding agent.</strong><br>
  Kurama signs in, so a key never has to be pasted into a chat.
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
    <img src="docs/assets/kurama-tour.webp" width="100%" alt="A tour of kurama in the terminal: one list of AWS roles, APIs, a database and a CSV file; Ctrl K opening the database; the GitHub API searched and called; the CSV queried with SQL and shown as a bar chart.">
  </picture>
</a>

*Recorded from kurama itself, with made-up accounts and data. [Step through it yourself](https://ynishimura.github.io/kurama/#watch).*

## What you can do

| You want to | Run | More |
| --- | --- | --- |
| See everything you can use, and whether it is ready | `kurama` | [Terminal UI](docs/guide/tui.md) |
| Run a command as an AWS role | `kurama exec dev -- aws s3 ls` | [Commands](docs/guide/usage.md) |
| Switch the role of this shell | `kurama env dev` | [Shell setup](docs/guide/install.md) |
| Open the AWS console as a role | `kurama console dev` | [The AWS console](docs/guide/usage.md#the-aws-console) |
| Call an API and keep one field of the answer | `kurama api github /user --jq .login` | [APIs and OAuth](docs/guide/api.md) |
| Search the operations of an API, fill in a form and send | `kurama api github` | [OpenAPI explorer](docs/guide/openapi.md) |
| Ask a CSV, JSONL or Parquet file in SQL, also on S3 | `kurama data orders.csv --query 'SELECT count(*) FROM orders'` | [Files and S3](docs/guide/data.md) |
| Look into PostgreSQL, MySQL, Aurora DSQL or SQLite | `kurama db app` | [Databases](docs/guide/databases.md) |
| See what your agent did | `kurama audit --watch` | [Audit log](docs/guide/agents.md#audit-log-kurama-audit) |

`dev` and `app` are names from your own configuration; `kurama status` lists them, and
the databases with `--kind db`.

GitHub, Google Sheets, Docs and Drive, Slack, Linear, Jira, Zendesk, Backlog, Contentful,
OpenAI, ElevenLabs and Fireworks come with their settings. Another API takes a few lines
where it accepts a key, OAuth 2.0 or an AWS signature, best with an OpenAPI description
or GraphQL.

## Start in a minute

**1. Connect something.** Run `kurama`, choose AWS or a provider and press Enter. It
asks for what it needs, and shows what it will write before it writes it. Or just call an
API, and it asks for the token on the way:

```sh
kurama api github /user
```

On macOS the token goes into your login keychain. If 1Password, AWS Secrets Manager or
Parameter Store has it already, give Kurama
[the reference](docs/guide/configuration.md#secret-references) instead; for an agent on
Linux, use one of these too, as it cannot read the [keyring of a desktop](docs/guide/install.md#requirements).

To switch roles in your own shell, add `eval "$(kurama init zsh)"` to `~/.zshrc`
(`kurama init bash` for Bash). Without it, `kurama env` and Enter on a role print the
credentials on the screen.

**2. Tell your agent.** This teaches Claude Code the commands of Kurama, and each API you
connected that has a description:

```sh
kurama agent install
```

For Codex or another agent, write in its `AGENTS.md` that it runs `kurama agent` first.

**3. Ask in plain words.** "List the GitHub issues assigned to me." "Why did last
night's import fail?" "How many orders shipped in August?"

No agent at hand, or no account? A file needs neither:
`kurama data orders.csv --query 'SELECT * FROM orders LIMIT 5'`.

## The key stays behind the gate

<p align="center">
  <img src="docs/assets/kurama-gate.webp" alt="The agent runs kurama api github /user --jq .login and sees only akari. Kurama, drawn as a fox in a torii gate, holds the key, the rules for agents and a log of its calls. GitHub gets an ordinary signed-in request." width="100%">
</p>

Kurama knows when Claude Code or Codex runs it, and is stricter then, with nothing to
set up. For another agent, set `KURAMA_AGENT=1` in its settings: until then Kurama takes
it for a person.

- **`kurama api` sends GET and HEAD only.** Another method is refused, and the agent is
  told to ask you. GraphQL is always a POST, so an API such as Linear needs
  [a line that allows it](docs/guide/agents.md#guardrails-for-agents-agent).
- **`kurama exec` makes an AWS role read-only** with the `ReadOnlyAccess` policy. A
  profile of IAM Identity Center or an IAM user cannot be narrowed, so it is refused
  until you agree.
- **`kurama db` only reads**, unless the database is configured with `allow_write = true`
  and the call has `--confirm`.
- **When you have to act, it ends** with exit code 3 and names the command for you to run.
- **The calls are in the audit log**: `api`, `exec`, `env`, `token`, `db`, `data` and
  `s3`, without secrets, headers or bodies.

These rules catch mistakes. They do not stop an agent that means to get around them: it
adds `--confirm` itself after your yes, `kurama exec` hands a credential to the command
it starts, and `kurama token` prints one, unless you pasted it. For a hard limit, give
the agent a token and a role that cannot do more. An answer can hold sensitive data
too, so pick the fields with `--jq`.

An assistant that is not in a terminal reaches the same APIs and data through the
[MCP server](docs/guide/mcp.md).

## Guide

| Page | What is in it |
| --- | --- |
| [Install](docs/guide/install.md) | Homebrew, the installer script, a build from source, shell setup, Linux, updating |
| [Commands](docs/guide/usage.md) | Shell, AWS, API and configuration commands by example, exit codes |
| [Terminal UI](docs/guide/tui.md) | The home screen, connecting AWS and providers, keys |
| [Configuration](docs/guide/configuration.md) | `config.toml`, and where secrets come from |
| [AWS sessions](docs/guide/aws.md) | MFA, how long a session lasts, a proxy for STS |
| [APIs and OAuth](docs/guide/api.md) · [OpenAPI explorer](docs/guide/openapi.md) | Sources of tokens, requests, SigV4, operations |
| [Files and S3](docs/guide/data.md) · [Databases](docs/guide/databases.md) | SQL on files and buckets, database connections |
| [Coding agents](docs/guide/agents.md) · [MCP server](docs/guide/mcp.md) | Skills, the rules, the audit log, remote clients |

`kurama agent` prints the guide for agents of the version you have, without a network.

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
