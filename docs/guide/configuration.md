# Configuration

[Guide](README.md) · [日本語](configuration.ja.md)

kurama reads `~/.config/kurama/config.toml`; set `KURAMA_CONFIG_PATH` to use
another file. Every key is optional. This page covers these sections:

- `[core]`: settings that do not depend on a provider;
- `[aws]`: AWS settings;
- `[onepassword]`: the 1Password CLI;
- `[auth.<name>]`: credential sources that are not AWS profiles, such as
  OAuth clients and API keys issued elsewhere;
- `[api.<name>]`: the APIs those sources are used with;
- `[tui]`: whether the screens take the mouse, and which AI they ask for SQL and jq
  ([Terminal UI](tui.md)).

`[openapi]` is in [OpenAPI explorer](openapi.md), `[agent]` and `[audit]` in
[Coding agents](agents.md), `[mcp]` and `[obsidian]` in [MCP server](mcp.md),
`[data.*]` and `[s3.*]` in [Files and S3](data.md), and `[db.*]` in
[Databases](databases.md).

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
prints the changed lines, with literal secrets redacted, and writes nothing. An agent
that changes its own rules this way is [asked about first](agents.md#what-you-are-asked).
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
# Optional: the proxy kurama's own STS requests go through (see "STS through a proxy" in docs/guide/aws.md).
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
[home screen](tui.md) makes such profiles from the start URL.
Where its login is missing or has ended, a run at a terminal opens the browser
and goes on once you approve it there; after some minutes without an answer it
gives up. `kurama login NAME` signs in up front, `--force` even where the login is still valid. Add
`--no-browser` for a page and a code to enter on another machine. A run without
a terminal, or an agent's, opens nothing: it exits 3 and names `kurama login
NAME`. `kurama status` shows the account, the role and how long the login lasts.

The login is a file in `~/.aws/sso/cache` that the AWS CLI and the AWS SDKs read
and write too. `aws sso login` and kurama use the login of each other. With an
`sso_session` kurama renews it without you, until IAM Identity Center ends the
session or you run `kurama logout NAME`. That ends the session and removes the
login for every profile that uses it, in the AWS CLI too. Role credentials that a
program got before stay valid until they expire, and the AWS CLI keeps some in
`~/.aws/cli/cache`. `kurama logout --all` leaves these logins and names the
command that ends each. Settings the AWS SDK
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
- `kurama status` shows `stored`, `none`, `stored, macOS asks` (after an upgrade, until
  you [allow the read](aws.md#keychain-prompts-and-unattended-use)) or `unreadable`, and
  `--ready` the command that asks for it;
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

## Secret references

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
[SECURITY.md](../../SECURITY.md) says who can read it.

Anything else is refused with its line, and a value that may be the secret
itself is not shown. Only `[db.*] username` also takes a name written out.

Nothing is resolved by `kurama status`, by `--dry-run` or by shell
completion. No resolved value is written to a file, a log or an error
message.
