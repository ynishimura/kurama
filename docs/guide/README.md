# Guide

[Kurama](../../README.md) · [日本語](README.ja.md)

New here? [Install](install.md) it, run `kurama`, and choose what to connect. The
[screens on the site](https://ynishimura.github.io/kurama/#watch) show what to expect.

| Page | Read it to |
| --- | --- |
| [Install](install.md) | install or update, set up the shell and tab completion, make the first switch, use Kurama on Linux, remove it |
| [Commands](usage.md) | find a command by example, learn what `env` and `exec` export, read an exit code |
| [Terminal UI](tui.md) | connect AWS or a provider without editing a file, look up a keyboard shortcut |
| [Configuration](configuration.md) | write `config.toml`, take a key from 1Password, AWS or the keychain |
| [AWS sessions](aws.md) | see how MFA codes and sessions work, send STS through a proxy |
| [APIs and OAuth](api.md) | add an OAuth source, call an API, sign requests for AWS APIs |
| [OpenAPI explorer](openapi.md) | browse and call the operations of an API, make a Skill of one |
| [Files and S3](data.md) | query CSV, JSONL, Parquet and SQLite files in SQL, browse a bucket |
| [Databases](databases.md) | connect PostgreSQL, MySQL, Aurora DSQL or SQLite, also through SSM |
| [Coding agents](agents.md) | teach an agent the commands, change what it may do, read the audit log |
| [MCP server](mcp.md) | serve the same APIs and data to an MCP client, here or remote |

Every command with its options is in the
[command reference](https://ynishimura.github.io/kurama/commands.html) and in
`kurama <command> --help`. Agents read [their own guide](../agents/kurama/start.md),
which `kurama agent` prints.
