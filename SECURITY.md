# Security policy

kurama handles AWS role credentials, MFA sessions, OAuth tokens and API keys.
A flaw that exposes one of them is the kind of report this policy is for.

## Reporting a vulnerability

Report it privately through GitHub: **Security > Report a vulnerability** on
this repository, or directly at
<https://github.com/ynishimura/kurama/security/advisories/new>. Do not open
a public issue, and do not include a real
credential in the report; a redacted value or a description of where it
appeared is enough.

Please include the kurama version (`kurama --version`), the command, the
relevant configuration with secrets replaced, and what you observed.

## Sharing diagnostics

Share only the version, command name, error code, exit status and the
steps you took. Replace account names, local paths and secret references.
Use the private reporting channel above if you suspect disclosure.

- API verbose output and dry runs summarize the method, origin, header
  count and payload size. HTTP errors retain status, OAuth rejections
  retain known protocol categories, and transport errors omit request URLs.
  Review operator-supplied names and file paths before sharing.
- HTTP MCP access logs record a fixed operation label, status and the
  configured client name on an admitted named request. The
  configured client can retain tool results. A raw response, a CLI JSON
  envelope, browser authorization instructions and an explicit credential
  handoff can carry private data. A child launched by `exec` controls its
  own output. Keep all of these out of support transcripts.
- Audit logs store names, time, agent mode, method, optional route template,
  status, outcome and duration. SQL is fingerprinted and exec keeps only
  the program. Diagnosis adds a request ID, caller UID and decision.
  `kurama mcp` adds a record of its own to each call, with the known tool (or
  `unknown`), the configured client label if there is one, the decision and an
  id that the record of the command has too. Check
  both log generations locally. They hold up to `[audit] max_bytes` each, and
  a client that sends enough calls, refused ones included, pushes older records out.
  A failed write gives a warning and preserves the command exit status.
  A gap in the log does not establish that no call took place.

## What is kept on this machine

| What | Where | Kept until |
| --- | --- | --- |
| MFA sessions and OAuth tokens | the login keychain, services `kurama-session` and `kurama-token` | they expire, or `kurama logout` |
| An API key or OAuth client secret you pasted | the login keychain, service `kurama-secret` | `kurama logout <source>`; `--all` leaves it |
| The login to IAM Identity Center that `kurama login` or a run got for you | `~/.aws/sso/cache` (mode 600), where the AWS CLI and the AWS SDKs keep and read theirs | it ends, or `kurama logout <profile>`; `--all` leaves it |
| Role credentials, and secrets read from 1Password or AWS | nowhere: the memory of the run, and the environment of the command `exec` starts | the run ends |

- On Linux nothing is kept until `KURAMA_SESSION_STORE` names a store, and a
  pasted key is kept only in the keyring of a desktop (`secret-service`).
- `config.toml` holds references (`keychain://<source>` for a pasted key). Beside the
  login to IAM Identity Center, the one file that kurama writes a credential into is
  the export script of `kurama env`: the shell function hands over a temporary file
  that only you can read (mode 600) and removes it as soon as the shell has read it.
- `config.toml` decides where a key is sent: a pasted one goes to the host of every
  `[api.*]` that names its source, and a client secret to the `token_url` and the
  `device_auth_url` of its source or, with an `issuer`, to the servers that the
  issuer names. A key of 1Password or AWS goes there likewise. Read a `config.toml`
  that someone else wrote, or that `KURAMA_CONFIG_PATH` points to, before you use it.
  `kurama login <source>` names the hosts, or the issuer, before it asks for a key,
  and a section name with a character that is not shown is refused, so it cannot
  change that line.
- Who can read a pasted key: macOS gives it to the kurama that wrote it and asks
  you before it gives it to another program, a new build of kurama included.
  On Linux every program with access to the unlocked keyring can read it.
- An agent that runs kurama as you can use the key: `kurama api` sends it to the
  host of the `[api.*]`, and a command under `kurama exec` has it in its
  environment and can print it. In an agent's run `kurama token` and `kurama env`
  do not print a pasted key, and `kurama logout` does not remove one. kurama knows
  such a run by a variable: one that Claude Code and Codex set on their commands,
  or `KURAMA_AGENT=1`. That declares the run and is no boundary against a program
  that changes its environment or edits config.toml.
- What the `[agent]` policy refuses an agent, the person at the Mac can allow with Touch
  ID or the login password, for one call. The agent cannot answer that question, and
  most of what it shows was written by the agent: read it, the host first. macOS shows
  512 characters: the method, the host and the path are whole or nobody is asked, and of a
  body, a command or a statement the question counts what is missing. It is no
  boundary against a program that sets out to get around kurama. That runs as the same
  user, so it can remove the variable that marks its run, edit config.toml by hand (the
  `kurama config` commands ask before an agent changes its rules), name another file with
  `KURAMA_CONFIG_PATH`, `HOME` or `XDG_CONFIG_HOME`, or use a credential without kurama.
  The rules of an `[api.<name>.agent]` hold for that section: an agent can add another
  one for the same service, give one without rules another `auth`, or change what an
  `[auth.*]` reads, and nobody is asked. Rules in `[agent]` hold for every API.
  A token or a role without a permission is the boundary.
- The terminal does not show a key while you paste it, nor what you type until it
  was tried. Before it is kept it is sent to one host at most, the one the
  preset's section names.

## What is in scope

- A credential, token, client secret or API key written to a file, printed on
  stdout or stderr, logged, or shown in `--dry-run` / `-v` output. The login of
  IAM Identity Center in `~/.aws/sso/cache` is not one: the AWS CLI and the AWS
  SDKs keep it there too, in a file only you can read.
- A credential sent to a host other than the one the configuration names
  (for example through a redirect, an OpenAPI description or a paginated
  `next` link).
- The shell integration (`kurama init zsh`, `env`, `exec`) evaluating
  something other than the export script kurama wrote.
- A request, AWS call or 1Password read that kurama makes without the
  configuration or the command asking for it.
- A question to an AI (`a` in the explorers) that goes out before you press Enter, to
  another AI than the box names, or with a credential, a host, a path or a value of a row,
  where the [guide](docs/guide/tui.md) does not say so; and a program that kurama starts
  for the answer and that gets a credential of your environment (but for one in the URL of
  a proxy), runs a tool, or stays behind.
- `kurama mcp --listen`, the one mode that serves requests from outside the
  machine: a request
  served without a matching token or outside its scope, a listener on an address other than
  loopback, or the token appearing in output, logs or a response. TLS is
  terminated by the proxy. The bearer identifies the configured client.
  Anyone who obtains it can use that client's permissions until rotation
  or removal and a listener restart.

The guarantees kurama is built to keep are listed as invariants in
[AGENTS.md](AGENTS.md#invariants).

## What is not in scope

- Access by someone who already controls your user account, your shell or
  your keychain.
- Weaknesses of the services kurama talks to (AWS, 1Password, an OAuth
  provider or an API).

## What happens next

You will get an acknowledgement within a week. Once the issue is confirmed, a
fix is prepared privately and released, and the advisory is published with
credit to you unless you ask otherwise. Only the latest release receives
security fixes.
