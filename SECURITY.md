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
  a client that sends enough calls, refused ones included, pushes older records out. Old files may contain concrete paths.
  A failed write gives a warning and preserves the command exit status.
  A gap in the log does not establish that no call took place.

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
- A secret you wrote as a literal in `config.toml` where a reference was
  accepted.

## What happens next

You will get an acknowledgement within a week. Once the issue is confirmed, a
fix is prepared privately and released, and the advisory is published with
credit to you unless you ask otherwise. Only the latest release receives
security fixes.
