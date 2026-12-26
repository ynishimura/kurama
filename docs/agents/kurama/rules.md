## Rules

- stdout carries data only. Progress lines (`# ...`), logs, `error[CODE]:`
  and `hint:` go to stderr, without ANSI colors when piped.
- Every command with `--json` takes `--jq FILTER` too, which implies it: each
  result of the filter on that JSON is a line on stdout, a string raw (what `jq -r`
  prints; `-r` is unknown), any other value compact. A string that has line breaks
  keeps them: `@tsv` and `tojson` write it on one line. No pipe to `jq` is needed. A
  filter that does not parse is a usage error (exit 2) before anything is read, sent
  or written. One that parses and does not fit the JSON is `JQ_ERROR` (exit 1) after
  the command ran: before running one that writes again, read what it wrote. So is a
  result that is no JSON: an object with a number as its key, or a division by zero,
  which `try` does not catch. A text made of one, as by `tojson`, is not checked. A
  command that failed reports its own error, whatever the filter made of the JSON.
  `OUTPUT_FAILED` (exit 1) is a stdout that took no more, such as a file on a full
  disk: here too the command had run.
- With `--json` or `--jq` a failure is one
  JSON error document on stderr instead of the `error[CODE]` and `hint:`
  lines, usage failures included:
  `{"schema_version": 1, "error": {"code", "category", "exit_code",
  "message", "hint", "retry", "next_actions": [{"message"}]}}`. `category`
  is `tool`, `usage`, `human` or `remote` (exit code 1 to 4); `retry` is
  `never` (also with exit code 3, after a person said no), `after_human`, or
  `read_only_retry` where nothing was done and the same
  call can work later (`db`, `diagnose`, and an `OAUTH_REJECTED` whose server is busy).
  Branch on `code` and `retry`, never on the message. With stderr not a terminal
  those runs print no progress line or log either, so stderr is empty or
  that one document (`api --pages` after its last page: the stop report
  `{"schema_version": 1, "pages": {...}}` instead, told apart by its
  `pages` key); `api --dry-run --json` puts its plan on stdout, and
  `-v` and a `--dry-run` without `--json` still print what they were
  asked for. That silence drops warnings too: `# warning: using the cached
  API description ...` (a stale OpenAPI description used because the server
  was unreachable) is not printed in JSON mode. A usage failure of `api` is
  `API_ARGUMENT_INVALID`; of `data`, `db` and `s3` it is `DATA_INVALID`,
  `DB_INVALID` and `S3_INVALID`, with or without `--json`; of the others it is
  `ARGUMENT_INVALID`, whose `hint` names `kurama <subcommand> --help`;
  a configuration kurama refuses is `CONFIG_INVALID`. Without `--json` the
  same failure is the text lines.
- Always pass a command. Plain `kurama` is the TUI and exits 2 without a
  terminal; `kurama api <API>` without a `TARGET` (the explorer) exits 2
  too. `--ops`, `--describe`, `--schema` and `--skill` are the explorer for scripts.
- Set `KURAMA_AGENT=1` when your harness is neither Claude Code nor Codex and
  runs commands on a pseudo terminal (a PTY, tmux, `script`): such a run is
  non-interactive whatever its streams are. No TUI opens (the exit 2 above), stdout is the same bytes a
  pipe gets (no laid-out JSON body), no progress line is rewritten, and no
  MFA code is asked for. It changes nothing else about how kurama
  authenticates.
- Nothing prompts without a terminal. An MFA code that 1Password does not
  give is asked of a person on the terminal; your run stops with
  `MFA_TOKEN_UNAVAILABLE` (exit code 3) instead, so ask the person to run
  `kurama login <profile>` and retry (with `[aws.session_cache]` off it refuses:
  they run the command itself). `login`, `env`, `exec`, `console`,
  `token` and `api` run `op` when they need a TOTP code, the long-term key or
  an `op://` client secret. Without a terminal the 1Password desktop app would
  ask a person to approve it, so kurama kills `op` after `[onepassword]
  timeout` seconds (default 30) and stops with `SECRET_UNAVAILABLE` (exit
  code 3, `MFA_PROVIDER_FAILED` for a TOTP code). To run unattended, give it
  a 1Password service account: export `OP_SERVICE_ACCOUNT_TOKEN`, or ask the
  person to store the token in a keychain entry with
  `security add-generic-password -a "$USER" -s <service> -w`, which reads it
  from a prompt instead of taking it on the command line, and name `<service>`
  in `[onepassword] service_account_keychain`. Never pass a token on a command
  line yourself. A grant that needs a browser or a code entry stops with exit
  code 3 instead of waiting.
- The keychain is a cache, not a requirement. macOS grants access per build
  signature, so a rebuilt kurama cannot read the entries an older one wrote.
  A token that cannot be cached is still returned and used, and the next run
  fetches a new one; an unreadable MFA session is fetched again. The
  service account token has no fallback, so an unreadable entry there leaves
  `op` asking a person, which the deadline then ends. The key a person pasted
  (`keychain://<source>`) has none either: a run that cannot read it stops with
  `SECRET_UNAVAILABLE` (exit code 3), and the hint is for the person.
- A key is pasted by a person at a terminal and never by you: do not ask for it
  in the conversation, on a command line or in a file. Write the section with
  `keychain://<source>` and ask them to run `kurama login <source>`. You use the
  key with `kurama api` and `kurama exec`; `kurama token` and `kurama env`, which
  would print it, and `kurama logout`, which would remove it for good, are
  `AGENT_POLICY_DENIED` for it in your run. When the provider refuses it
  (`API_HTTP_ERROR` with HTTP 401, `OAUTH_REJECTED`), ask for the
  `kurama login <source> --force` of the hint.
- On Linux your runs keep and find a session or a token only with
  `KURAMA_SESSION_STORE=kernel` in their environment, and a person's
  `kurama login` reaches you only with the same setting in theirs. Every
  program of the user can read that keyring, so setting it is the person's
  decision: ask, do not set it yourself. Without it each call gets its own;
  kurama writes no file instead, and the desktop keyring is never an agent's.
  `kurama status --json` reports `not_kept` with `not_kept_because`.
- An `op://` reference is `op://<vault>/<item>/<field>` and the item part
  cannot contain `(`, `)` or a space-separated title with those: use the
  item's id (`op item list --vault <vault>`) when the title has them, or
  `op read` refuses the reference before anything is fetched. A secret AWS
  holds is `aws-secrets://` or `aws-ssm://` instead and needs no `op` at all;
  `kurama agent setup` has the grammar and the permissions.
- Parallel `kurama api` calls on one source refresh the token once; the
  others wait for the lock and reuse it.
- A rebuilt binary is not on the keychain's access list, and your run opens
  no dialog to add it, also where it has a terminal. Cached MFA sessions and stored tokens then read
  as `macOS denied this build access to the keychain entry`, one line per
  process however many entries were refused (each is named at debug under
  `RUST_LOG=kurama=debug`): `status` shows
  the session as `stored_unreadable` in every run, `env` and `exec` fetch a fresh session (one
  more `op` call), and a stored token that cannot be read counts as no token;
  a grant that needs a person then exits 3 with the `kurama login <source>`
  hint, while a `client_credentials` source fetches a new token and succeeds.
  Ask the person to run kurama once in a terminal and choose Always Allow, or
  to install it with `cargo xtask install-signed` so the signature stops
  changing. Either way you can keep working: the keychain is a cache, except for
  a pasted key, which waits for that one approval.
- An agent's run is held to the `[agent]` policy; a person's run never is. Yours
  is one when your harness is Claude Code or Codex, or when the environment sets
  `KURAMA_AGENT` (to anything but empty). Never unset what marks your run
  (`KURAMA_AGENT`, `CLAUDE_CODE_CHILD_SESSION`, `CODEX_THREAD_ID`). On its own `api` sends only
  the methods in `allow_methods` (default `GET`, `HEAD`), to paths no
  `deny_paths` pattern matches and, when `allow_paths` is set, one of its
  patterns does (`*` is any run of characters; the query is never matched). A
  method that a header names (`X-HTTP-Method-Override` and its like) is held to
  `allow_methods` too.
  A path counts as it is sent and as a server may decode it: `deny_paths`
  refuses either, `allow_paths` needs both, and an encoded `..` is refused.
  Each page of `--pages` is held to
  the rules;
  `[api.<name>.agent]` replaces those keys for one API. `exec` and
  `env` of an AWS profile attach ReadOnlyAccess (`exec_readonly`, default true), and
  a call they need more for ends with AWS's own access denied.
- What goes beyond that, a person allows, one call at a time: a method or a path of
  `api` that the policy does not allow, `db --commit` (where the section has
  `allow_write = true`), `exec` and `env` with `--full-access` for all permissions of a
  role, and `exec` and `env` of a profile that cannot be made read-only: one
  without `role_arn` (an IAM user or SSO), with a `web_identity_token_file` or a
  `credential_source`, or with a role that only `~/.aws/credentials` names,
  `console` without `--readonly`, and a
  `kurama config` command that changes these rules: `[agent]`, an `[api.<name>]`
  that has rules of its own, `allow_write = true` of a database, `[audit]`, `[mcp]` or
  `[obsidian]`. The dialog has room for a few keys: change them in small steps, and see
  with `--dry-run` whether the person would be asked.
  Run the command: macOS shows the person the call and takes Touch ID or their password,
  and the command goes on when they agree. Do not ask in the chat first. Tell them what
  the call is for before you run it, since the dialog shows what it does and not why, and
  of a script in a file or on stdin not even that. It
  waits 60 seconds, so give the command at least two minutes.
  One yes is for that one command; put what belongs together into one where you can.
- `AGENT_POLICY_DENIED` (exit code 3) says why it did not go through. The person
  *did not agree*: do not run it again, in another form either, and go on without it.
  They *did not answer within 60 seconds*: say what it is for, and run it once more when
  they are there. *Nobody could be asked* (a locked screen, SSH, Linux, a call through
  `kurama mcp`): give them the command, which they run themselves in a
  terminal. *Nobody is asked, because macOS shows 512 characters* and the question needs
  more: of config.toml, change fewer keys in one command. Where one key alone is too long,
  and for a call, whose path they have to see whole, give them the command to run
  themselves. Nothing was sent or saved. Never change `[agent]` or
  `[api.<name>.agent]` on your own to get through, never edit them in the file, and never
  name another file (`KURAMA_CONFIG_PATH`, `HOME`, `XDG_CONFIG_HOME`).
- `console --no-browser` is always refused: its URL signs a person in. The question
  comes before any credential is read; for an operation that has moved to another path
  since its description was cached, it comes after that was fetched again, and nothing
  is sent before the answer. Where fetching the description takes the API's credential
  (`openapi_auth`), an `operationId` is decided by the cached copy, however old.
  One it does not have is `API_SPEC_UNAVAILABLE` (exit code 1): run the
  `kurama api <API> --ops --refresh-spec` of the hint yourself, which lists the
  right names, then your command again, or give the target as
  `METHOD /path/{param}`. When the hint of an `AGENT_POLICY_DENIED` or of an error in
  your input names that command, the copy decided about the call: run it once, in case the
  operation has changed. A `--dry-run` sends nothing and asks nobody; that
  of `api` says whether the person would be asked about the call or it is refused.
  `api` with a description file (`./openapi.yaml`) in place of a section has no
  policy to be held to: you can read the file, and sending is
  `API_ARGUMENT_INVALID` (exit 2), and nobody is asked.
- Each `api`, `exec`, `env`, `console`, `token`, `db`, `data`, `s3` and `obsidian` call of
  an agent's run, and each `config` command that asks the person, is recorded in the audit
  log without a secret, a query string, a header
  or a body; `kurama audit --json` lists what the person will see, and
  `kurama audit --watch` is the screen where they watch it live (a
  terminal screen: never open it yourself).
