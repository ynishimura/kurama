# Changelog

User-visible changes, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/); before 1.0, a minor version may
change the command line or the configuration.

Add an entry under `Unreleased` with every change a user can see: a command,
an option, a configuration key, an error code, an exit code or an output
format. Internal changes need none. The `CHANGELOG entry` check fails a pull
request that changes what `kurama inventory` enumerates without one
(`.github/changelog-check.sh BASE` runs it locally); the label `no-changelog`
skips it.

## Unreleased

## 0.6.0 - 2026-12-28

### Added

- `kurama data` reads SQLite files, and several inputs in one command:
  `kurama data events.csv shop.db --query 'SELECT ... FROM events e JOIN shop.customers c
  ON c.id = e.customer_id'`. A table is `FILE.TABLE`, `--tables` lists them, and
  `--describe`, `--preview`, `--summary`, `--export` and the explorer take them. Only the
  tables that the request names are read, in one read transaction, and the file does not
  change.
  - A column that holds several types of values is read as text, and
    `meta.sources[].mixed_columns` and a note name it.
  - `--from` can be given several times, and a source of a `[data.<name>]` can be a SQLite
    file. With several inputs each has its own name only.
  - The whole file counts for `--max-source-bytes`, and `DATA_INVALID` comes before a row
    is read.
  - The error of `kurama db FILE --query` for a table that the file does not have names
    this form.

- In the explorers of `kurama db`, `kurama data` and `kurama api`, `a` (`Ctrl-G` where
  letters are typed) asks an AI for the SQL or the jq. Type the question and press Enter:
  it goes with the engine, the tables, their columns and types, or with the paths of the
  response. It has names and types, and no host, user or path of a file. A statement or
  filter that failed goes back with its error, by `a` and Enter.
  - Enter asks the AI that the box names: a model in Ollama first, then Claude Code or
    Codex, where they are there. The box says before Enter where the question goes, and
    whether that is this computer. `Tab` names the next one, `Esc` stops it, and so do 60
    seconds. The answer waits for Enter like a pasted one.
  - The AI gets no rows, so it is asked to name a value that it had to guess, such as
    `status = 'paid'`, in a comment on the first line.
  - `Ctrl-Y` copies the question for any other AI, and Enter does where none is found.
  - `[tui] ask` in config.toml is `"ollama"`, `"claude"` or `"codex"` for the one to ask
    first, a list of words for a command of your own, or `"copy"` to ask none. An agent
    that changes it asks the person first.
- A paste over the tables, a result or a response of these explorers is the answer: the
  statement or filter in it takes the place of the one there, and `Ctrl-Z` brings the last
  one back. A statement runs with Enter and not before; a filter shows its preview at
  once. A paste without either changes nothing. In the box of the question, in a search and
  inside a statement that is being typed, a paste is text.
- The SQL tab and the jq box say how many lines of a long statement or filter are above and
  below, and Up and Down go through them.

### Changed

- `kurama logout <profile>` ends the login of IAM Identity Center that gives the profile
  its keys: the session at IAM Identity Center, and the login in `~/.aws/sso/cache`. It
  said that there was nothing to log out. This logs out every profile that uses the login,
  and the AWS CLI. Where IAM Identity Center does not answer, the login goes from this
  machine and a warning says that the session may go on. `--all` leaves these logins and
  names the command that ends each.
- **Breaking:** what an agent may not do on its own, a person at the Mac allows with Touch
  ID or the login password, where the agent's `--confirm` said that you had. macOS shows
  what kurama would do, where, with whose credential, and what the agent wrote, with a
  count of what does not fit; a yes is for one call, and a request that changes after it is
  asked again. Where the path of a call, the start of a statement or a command, or a change
  of config.toml does not fit, nobody is asked and it is refused.
  - It covers the methods and paths `[agent]` does not allow `kurama api`, `kurama db
    --commit` where the section has `allow_write = true`, `kurama exec` and `kurama
    env` with an IAM user or a profile of IAM Identity Center, and `kurama console` without
    `--readonly`, which asked nobody.
  - `kurama config add`, `set`, `unset` and `remove` ask before they save where an agent
    changes the rules for agents: `[agent]`, an `[api.<name>]` that has rules of its
    own, `allow_write = true` of a database, `[audit]`, `[mcp]`, `[obsidian]` or
    `[tui] ask`.
    `--dry-run` says so.
  - `kurama exec` and `kurama env` of a role stay read-only for an agent. The new
    `--full-access` asks you for all its permissions; in your own run it changes nothing.
  - `--confirm` is gone. After a no, 60 seconds without an answer, or where nobody can be
    asked (a locked screen, SSH, Linux, a Mac without a password, `kurama mcp`), the call
    is `AGENT_POLICY_DENIED`, exit code 3, and the message says which it was. `retry` of
    the JSON error is `never` after a no.
  - `KURAMA_AGENT=0` no longer makes a run a person's: any value that is not empty marks
    an agent's run, and none undoes the variables of Claude Code and Codex.
  - A `credential_process` with `kurama env <profile> --confirm --json` needs
    `--full-access` in its place, and asks each time an agent's tool runs it.
  - `kurama api --dry-run --json` says `needs_approval` where it said `needs_confirm`. The
    audit log has the answer as `approval`, and `kurama audit` lists it under `ASKED`. The
    log has `kurama console` too, and each `kurama config` command that asks you.
- **Breaking:** `args.from` of a `kurama data` request is a list, also for one input:
  `{"from": ["orders.csv"]}`. The `next_actions` of `kurama s3` have it as one too.
- A statement of `kurama data` that fails because a value does not fit a type says
  `check the input format`, and no longer that memory or disk can be the reason.
  One that fails over a broken row says that the row of the CSV or JSONL input is at fault.
- The jq box knows the fields of a list from the fullest of its first 100 items, and no
  longer from the first one, where a field can be `null` or missing.
- `env` is not in the jq of kurama, as `$ENV` was not: a filter reads the response and
  nothing of the machine.
- A SQLite file whose writer crashed in the middle of a change is `DB_FAILED` with
  what to do about it. It was `DB_REJECTED` with `attempt to write a readonly database`.
- A `[data.<name>]` whose name ends in `.db`, `.sqlite` or `.sqlite3` is
  `CONFIG_INVALID`: `kurama data` reads the word as a file.
- A table of config.toml that is written as a list (`agent = [["GET"], [], []]`), which
  kurama took by the order of its values, is `CONFIG_INVALID` with its line.
- **Breaking:** the operation stands before `--describe` and `--schema` of `kurama api`,
  where a call has it: `kurama api <API> <OP> --describe`, `kurama api <API> <OP>
  --schema`. Both are flags that say what to do with it, so a call with one of them
  added is described and not sent. `--schema` without an operation is the contract of
  the whole API, as before.
  - `--schema=<OP>` and `--describe=<OP>` are refused, and `--describe` without an
    operation and `--skill` with one too; each error has the command to type.
  - A path is enough: `kurama api github /user --describe` is about its `GET`, the
    method of `-X`, or its `POST` with `-d`.
  - `API_PARAMETER_MISSING`, the Skill of `--skill` and the MCP server use the new form.
    For a Skill that is installed, run `kurama api <API> --skill` and `kurama agent
    install` again.
- The home screen and `kurama status` open no keychain dialog. After an upgrade macOS
  asked for every stored session, token and pasted key, one dialog after the other,
  before the list was there. Now it asks when an entry is used, for that entry alone.
  Until then its row says `stored, macOS asks`, and `kurama status --json`
  `stored_unreadable` in `session` or `token`, where it said `unreadable`: that is a
  keychain error now, such as an entry that is no JSON. An agent's run opens no dialog
  either, also in a terminal: the hint is for the person.
- `kurama console`, and <kbd>o</kbd> on the home screen, open the console in the `region`
  of the profile, or in that of `[default]`. The console chose one before.

### Fixed

- `--query` and `--execute` of `kurama db`, and `--query` of `kurama data`, take a
  statement that starts with a comment (`-- open orders`), and `--param` takes a negative
  number. They were refused as an unknown argument.
- Where IAM Identity Center refuses the role of a profile, the error names the permission
  set and the account, and the hint says to correct them or to ask for the assignment. It
  spoke of the trust policy of a role, which has no part in it.
- `kurama status --ready` says `will_prompt` where 1Password needs the service account and
  the keychain has no token for it, or does not give it to this build. It said `ready`.
- `kurama api` refuses a method that is no word of HTTP, in `-X` or in a header such as
  `X-HTTP-Method`, as `API_ARGUMENT_INVALID`.
- On macOS kurama opens the browser with `/usr/bin/open` and no longer with the first
  `open` in `PATH`.
- The `headers` of `[api.<name>]` go with a GraphQL introspection and with an `openapi` or
  `discovery` URL on the origin of `base_url`, where a header can name the version of the
  schema. Its cached copy is for these headers alone.
- A credential in the query of a URL (`query` of `kind = "token"`) leaves the rest of the
  query as it was typed: `b%20c` became `b+c` and `%FF` `%EF%BF%BD`.
- A JSON object given for an operation whose body is `application/x-www-form-urlencoded`
  is sent as a form, where the JSON text went out under that media type and a server read
  nothing. `-d '{"amount": 100, "metadata": {"order": 1}}'` is
  `amount=100&metadata[order]=1`, in the styles of the `encoding` of the description where
  it has them. `--describe` and the explorer start such a body as JSON, and `--dry-run`
  says `a form` (`"form": true` of `--json`). A body that does not begin with `{` is
  sent as it is typed, and JSON with a mistake is refused.
- A `POST`, `PUT` or `PATCH` without a body says `Content-Length: 0`, for the servers
  that answer 411 where it is not there.
- A command in a hint can be copied as it is where kurama knows what belongs in it: the
  operation after `API_PARAMETER_MISSING`, the profile of `kurama login` after
  `MFA_TOKEN_UNAVAILABLE` and `STS_ACCESS_DENIED`, and `--ops` without a `[QUERY]` that a
  shell takes for a pattern.
- `kurama data report.json` on a file that is there says which formats are read and how a
  JSON list becomes one of them, where it said `unknown data workspace`.
- A TARGET with a `#` in its query is refused before the API's description is fetched,
  also in `METHOD /path`.
- `op` is started once for each answer it gives: twice for a login with a one-time
  password and keys from 1Password, where it was four times. Where 1Password is locked,
  or its prompt was dismissed, the prompt is not shown a second time.
- A small API description whose schemas refer to each other is read within a bound. A
  parameter, a body or a response of more than 5000 schemas is followed one level less
  deep, until it fits; each place where it is cut is a `depth_bound` of `kurama api <API>
  --schema`. In a debug build `--ops` of a file of 43 KB with 60 operations took 117
  seconds and 14 GB, and takes 4 seconds and 70 MB.
- `kurama api <API> --schema` names a `depth_bound` also where all it did not read are
  required names, and none where it is an empty schema. An `enum` with `nullable` has
  `null` on the last level too.
- The warning for a `$ref` that does not resolve comes for every one an operation leads
  to, also deeper than a schema is read and in an alternative that is not.
- Every method of a Google Discovery Document is an operation, also where several have
  one path template, as `GET v2/{+name}` in Cloud Run. Only the first of them was, with
  a warning for each of the others. `--ops` lists the methods in the order of the document.
- `kurama api <API> query.viewer` on a GraphQL API such as GitHub's is answered. Without
  `--select` it asked for the fields that need an argument too, such as
  `isSponsoredBy(accountLogin:)`, and the server refused the whole query. They are left
  out; `--select` names one with its argument, and the error for a type that has only
  such fields says how: `price(currency: String!)`.
- Completion of `--jq` offers the fields of the operation that is named, also where
  another one has its method and path: `query.viewer` offered those of the first query of
  the schema. For a GraphQL operation they begin where the answer has them, at
  `.data.viewer`, and the endpoint itself has none.
- The endpoint of a GraphQL API, such as `POST /graphql`, is no operation for `--describe`
  and `--schema`: it is `API_OPERATION_NOT_FOUND`. The answer was the first field of the
  schema.
- A number in a GraphQL variable, by `-d` or by `-P`, is sent as it is written.
  `1234567890.1234567890123` arrived as `1234567890.1234567`, and an integer of more
  than 20 digits as `1.2345678901234568e+22`.
- `NO`, `yes`, `on` and `y` in an API description in YAML are texts and no booleans, as
  in YAML 1.2, which OpenAPI asks for. `enum: [SE, NO, DK]` was `SE|false|DK`, so
  `-P country=NO` was refused, and a parameter with the name `y` or `n` could not be
  given. The words are no longer `true` for `required`, `deprecated` and `nullable`
  either: write `true`. `1_000` and `0123` are texts too, while `0b10` stays a number. A
  property with the name `null` no longer makes the whole description `API_SPEC_INVALID`.
- A description in YAML with an integer outside 64 bits is read, as the same one in JSON
  is. The one that OpenAI publishes was `API_SPEC_INVALID` (`JSON number out of range`)
  for its `minimum: -9223372036854776000`.
- An error about an API description names the line and nothing of the text.
- `-P` takes an integer of any length and sends it as it is typed. One over
  9223372036854775807 was "not an integer".
- A number in the `body`, `params` or `query` of the MCP tool `call_api` is sent as the
  client wrote it, over stdio and HTTP. An id of 25 digits arrived as
  `1.2345678901234568e+24`.
- `--jq` gives what jq gives where it gave something else with exit 0:
  - `from_entries` reads the `Key` and `Value` of AWS tags, and `name`. The tags were
    `{null:null}`. An entry without a name is an error.
  - `join` leaves a null empty, where it wrote `null`, and refuses a list in the list.
  - `flatten(1)` of an empty list is `[]` and no `null`, and `tonumber` of an empty text
    is an error, where it dropped the element.
  - A result that is no JSON is `JQ_ERROR`: an object with a number as its key was
    printed as `{1:"x"}`, and a division by zero as `NaN`.
- The order of the parts of an `allOf` changes nothing in `kurama api <API> --schema` and
  `--describe`. Where one part forbids other names and another has a rule for them, a
  property of a third part could be without that rule.
- `INDEX` and `IN` work in a `--jq` filter.
- The body in the envelope of `--include`, in the answer of the MCP tool `call_api` and
  under `--sample` has the numbers as the server wrote them. An id of 25 digits was
  `1.2345678901234568e+24`, and `1.10` was `1.1`.
- A `--jq` filter that recurses too deep or never ends is `JQ_ERROR`. It ended kurama, or
  went on for ever: after a `POST` nothing said that the call was made, and the audit log
  did not have it; the explorer left the terminal in raw mode, also from a preview while
  the filter was typed. A filter runs in a process of its own now, for 5 seconds at most.
- The API explorer shows the lines of a filter's output as lines, and a tab as spaces. An
  output with several lines was one line, cut at the edge of the pane.
- `kurama data 'rep[1].csv'` reads that file. It read `rep1.csv` where there was one, and
  refused the file where there was none. A name with `?` or `*`, and a file in a directory
  like `app [slug]`, are read too, and the home screen lists them. Only one with a `\` as
  well is refused. The S3 explorer no longer offers `kurama data` for a key with such a
  character, which it cannot read.
- `kurama data` says when it guessed the order of a date: `01/02/2024` in a CSV is mostly
  read with the day first, where no date settles it. `meta.sources` has
  `guessed_date_format` or `guessed_timestamp_format`, and the text output a note.
- `kurama status --ready` says `needs_human` where a source needs the 1Password CLI and it
  is not installed, with the path it looked at. It said `ready` or `will_prompt`, and the
  run failed. The hint of `SECRET_UNAVAILABLE` names `[onepassword] cli_path`.
- `kurama unset` works with a configuration that does not load. It clears the variables
  that `kurama env` set in this shell, and no longer every `env_var` of the
  configuration, which can be variables of your own.
- The audit log has the `kurama token` and `kurama s3` calls of an agent.
- `aws_profile` of an `[api.*]` signs for hosts of the AWS European Sovereign Cloud
  (`amazonaws.eu`) without `service` and `region`.
- `kurama mcp` answers a line that is not UTF-8 with a parse error, where it ended.

## 0.5.1 - 2026-12-26

This is 0.5.0, which was published without its binaries.

In short:

- **Upgrade if you use `kurama db --execute --rollback`**: it could keep the change
  (see Security).
- `kurama` alone is enough to begin. The home screen lists what this directory and
  this machine have, and Enter connects AWS (IAM Identity Center included) or a
  provider. A pasted API key is kept in the login keychain.
- What an agent types first works more often, or is answered with the right form.
  Numbers are numbers, and `kurama agent` prints one short page.
- A login stays when its server fails for a moment, and commands started together share
  one token refresh and one MFA code.
- `kurama db` ends every run, and says whether a change was kept.

Before you upgrade:

- A command that Claude Code or Codex runs follows the `[agent]` rules now, without
  `KURAMA_AGENT`.
- A script that reads `kurama api --json` for the status or the headers needs
  `--include`, and one that filters `--pages` gets one list.
- `rows` of `db` and `data` have numbers and booleans where they had strings.
- `kurama api -P` writes a JSON object or list for a query parameter in the style of the
  description. An API that wants the JSON text itself, against its description, gets it
  with a plain path: `kurama api NAME '/path?filter=...'`.
- A `kind = "token"` source with a `header` of its own sends the key alone. Where the
  service wants `Bearer`, say so with `format`.
- A `client_secret` written out in `config.toml` is refused, and so is a URL with a user
  name or a password. A `Host` header beside a credential goes into `headers` of the
  `[api.<name>]`, not into `-H`. `kurama config check` names each line to change.
- `kurama mcp` refuses an argument that its tool does not have.
- On MySQL `||` is OR again and `NOW()` is in the time zone of the server, unless the
  server says otherwise.
- `kurama agent --kind NAME --json` is `kurama agent NAME --json`.
- The proxy in front of `kurama mcp --listen` has to send the upstream Host.

### Added

- `kurama exec <SOURCE> --env-var NAME -- <command>` gives the token of an `[auth.*]`
  source to the command in the variable the command reads, instead of `env_var`.
- An HTTP 404 of a path that was typed names `kurama api <NAME> --ops`, which lists the
  paths there are, where the section has an API description.
- `kurama diagnose ARN` in a terminal offers the `[agent.step_functions]` that allows
  the state machine, where config.toml has none. It takes the AWS profile whose role
  is in the ARN's account and region, asks which one where there are several, shows
  the section and adds it once you answer `y`. A section that is there is never
  changed, and an agent's run or one without a terminal is refused as before.
- The home screen has a row `claude-code` while Claude Code is used on the machine and
  does not have kurama's Skill: Enter adds it, as `kurama agent install --offline`
  does.
- `kurama audit --watch` narrows the calls: `/` keeps the ones that have every word
  typed, such as `agent refused` or a target. The title says on which day the log
  starts, and an `mcp` decision what it means. A line of the log that cannot be read
  is counted there, in `kurama audit` and as `unreadable_lines` in its `--json`; one
  that was not UTF-8 stopped the whole listing.
- `kurama api github /user` works on a machine with nothing configured. Where the
  name is a preset's and no section has it, a run at a terminal first asks for the
  key, as `kurama preset setup github` does, tries it, keeps it, writes the sections
  and then answers the call. `kurama api github` alone, `exec`, `env`, `token` and
  `login` do so too. A question that is given up writes nothing and ends the command.
  Where a preset needs more than a key, the error names the command that takes the
  rest. So it does where the sections would use an `[auth.*]` that is there already:
  that one is neither changed nor used without `kurama preset setup`.
  - Without a terminal, in an agent's run and on `--dry-run`, nothing is asked. The
    error is still `API_NOT_FOUND` or `PROFILE_NOT_FOUND` (exit 2), and its hint is
    now ``run `kurama preset setup github` in a terminal``. `kurama status github`
    has the same hint.
  - The hint of a name that is nowhere names `kurama preset`, which lists the
    providers, and the one of `API_OPERATION_NOT_FOUND` says that a path starts
    with `/`.
- Paste an API key and it is kept in the login keychain (service `kurama-secret`;
  on Linux the keyring of a desktop with `KURAMA_SESSION_STORE=secret-service`).
  1Password or AWS are no longer needed to connect a provider.
  - `kurama preset setup <ID>` in a terminal asks for the token or client secret that
    `--set` does not name, without showing it. It tries a token with the preset's
    first read: one the provider refuses is asked for again, and nothing is kept
    or written before the provider took it. A token that is known and may not do
    that read (HTTP 403) is kept, and `--offline` keeps one untried. A token that
    was there before is still there when the setup fails.
  - The home screen takes a key in the same dialog as a reference, as dots, and
    tries it on `Ctrl-S`. An API whose key is not kept says `needs a key`, and Enter
    asks for it and then opens the explorer.
  - `token = "keychain://<name>"` and `client_secret = "keychain://<name>"` of
    `[auth.<name>]` name such a key. `kurama login <name>` says which hosts
    config.toml sends it to, or which issuer names them, and asks for it. `--force`
    asks for a new one, and Enter alone leaves the one that is there. A client secret
    is kept once the grant with it worked. `kurama
    logout <name>` removes the key, whatever config.toml says of the name. `logout --all`
    leaves it and says so, and an edit that takes the last `keychain://<name>` out
    of config.toml names the command that removes it.
  - `kurama status` shows such a source as `stored`, `none` or `unreadable`, and
    `--ready` names `kurama login <name>`.
  - Where a provider refuses such a key (HTTP 401, or `OAUTH_REJECTED` for a client
    secret), the hint and the API explorer name `kurama login <name> --force`.
  - An agent's run uses the key with `kurama api` and `kurama exec` and is never
    asked for one: `SECRET_UNAVAILABLE` (exit 3) with the command a person runs.
    Under `KURAMA_AGENT=1`, `kurama token` and `kurama env`, which would print it,
    and `kurama logout`, which would remove it, are `AGENT_POLICY_DENIED`.
  - A key that is there and cannot be read (a locked keychain, a new build of
    kurama that macOS has not been told to allow) is `SECRET_UNAVAILABLE` too, and
    is never replaced without you: `kurama preset setup` and the home screen say so
    before they ask for another one.
- A paste into an input of a screen is text and presses no key: its line end no
  longer answers the question or runs the statement, and a statement of several
  lines is taken whole. Where no input is open, a paste does nothing.
- kurama signs in to IAM Identity Center itself; the AWS CLI is not needed for
  it. Where the login of an SSO profile is missing or has ended, a run at a
  terminal and Enter on the home screen open the browser, wait for you to approve
  it and go on with what you asked for. `kurama login NAME` does it up front, with
  `--force` for a new login and `--no-browser` for a page and a code to use on
  another machine. The login is the file the AWS CLI and the AWS SDKs keep in
  `~/.aws/sso/cache`, so each uses the login of the other.
- The audit log connects each `kurama mcp` call to what it did. Every
  `tools/call`, over stdio and with a shared token too, has an `mcp` entry with
  the server's `decision` and a `call_id`, and the entry of the command it
  started has the same `call_id`. A call whose command did not end adds an entry
  with the decision `interrupted`.
- `kurama api --max-bytes BYTES` and `max_response_bytes` in an `[api.*]` limit
  how much of a response, or of a description's URL, is read. A longer 2xx
  response is the new `API_RESPONSE_TOO_LONG` (exit 1) with nothing on stdout.
  The default is 256 MiB, where there was no limit before, and still none with
  `--output PATH`.
- `kurama api --output PATH` writes the body as it arrives and no longer holds it
  in memory. `--timeout` is then the longest pause of the download; it used to
  end one that took longer than 60 seconds.
- `kurama api <API> <TARGET> --dry-run` says what an agent's run of the call is
  told by the `[agent]` rules: allowed, `--confirm` needed with the rule that
  decides, or refused. `--dry-run --json` has it as `agent`.
- Commands run in a terminal ask for the MFA code when 1Password has none:
  `MFA code for arn:aws:iam::123456789012:mfa/me:` on stderr. This covers
  `login`, `env`, `exec`, `console`, `token`, `s3`, `db`, `data`, `diagnose`, and
  `api` with a request on the command line; it was `MFA_TOKEN_UNAVAILABLE` everywhere but
  on the home screen. A code AWS rejects is asked for again, up to three codes.
  Without a terminal, in an agent's run and once an explorer was opened, nothing
  is asked and the exit code is still 3.
- The home screen is one list: AWS profiles, APIs, sources without an API,
  databases, data and S3 connections together, and below them, marked `+`, what can
  be connected. The tabs narrow it, with the new `0` for all of it, `/` finds a row
  by its kind and name, and the key hints name what Enter does to the selected one. The state is `ready`, with the time left where a login ends, what the
  row needs first (`needs login`, `needs an MFA code`), or nothing where kurama does
  not know; the details keep the words of `kurama status`.
- Enter on an API whose login is missing or has ended runs `kurama login` first and
  then opens the explorer.
- `Ctrl-C` while a command the home screen left for waits, for a login in the browser,
  a key or an MFA code, gives that up and returns to the list; it ended kurama. The
  lines of `kurama login` that say how long it waits name the key.
- The home screen connects AWS: Enter on `+ aws`, `a`, or `connect aws` in the
  `Ctrl-K` palette asks for the start URL of your company's IAM Identity Center,
  signs in with the browser, lists your accounts and roles and adds a profile for
  each role you mark to `~/.aws/config`, after it showed the lines. It asks for the
  region where the URL does not have it, uses an `[sso-session]` of the same start
  URL again, and changes nothing else in the file: a name that is there in any form is
  not given again, and a file with a section twice is left alone
  (`CONFIG_WRITE_FAILED`). `Ctrl-R` among the roles logs in again. No AWS CLI is needed.
- The home screen works without a configuration: it lists the SQLite, CSV,
  JSONL and Parquet files of the current directory, opens them in an explorer,
  and lists AWS and the providers of `kurama preset` to connect. A profile that
  `aws configure` made meanwhile is listed once the box that names the command is
  closed.
- The home screen connects a provider: Enter on it, `a` from everywhere, or
  `connect github` in the `Ctrl-K` palette writes the sections `kurama preset setup`
  writes, and installs no Agent Skill. It asks for what the preset needs, shows the
  TOML, writes it on `Ctrl-S` and selects the new API.
- Enter on an API without a description, or on a source without a login, opens a
  box that says what to do instead of one line that the next key cleared.
- The screens fit a light terminal background: they ask the terminal for its
  color and use darker shades of the same palette. A terminal that does not
  answer gets the colors for a dark one, four of them a shade lighter than
  before, so that they read on One Dark and Nord too.
- The mouse works in every screen: the wheel moves the pane under the pointer, and
  a click selects a row, a cell or a tab and starts nothing. `[tui] mouse = false` leaves
  the mouse to the terminal; the help says how to select text while it is on.
- `kurama api ./openapi.yaml` works without a configuration: `--ops`,
  `--describe`, `--schema`, an operation, and the explorer on a terminal. The
  request goes to the first absolute server URL of the description or to the new
  `--base-url URL`, and carries no configured credential or header. The home
  screen lists the `openapi.*` and `swagger.*` files of the current
  directory. An agent's run reads a description file but still needs an `[api.*]`
  section to send a request.
- `kurama data <WORKSPACE>` on a terminal, and `--explore` after a path or an S3
  URL, open an explorer: columns, first rows and one read-only SELECT at a time,
  with the limits of the command line. Enter on a Data row of the home screen opens it.
- A SELECT of `kurama data` that does not run says what is wrong and where: `no
  column "amout" here (line 1, column 8)`. An unknown table, a syntax error and a
  statement that is not one SELECT have messages of their own, `next_actions` names the column or table when one is close, and the
  data explorer shows the reason under the statement with the cursor at the place.
  The code stays `DATA_INVALID` (exit 2). S3 refusing a read while the SELECT is
  checked is `DATA_REJECTED` (exit 4) now.
- The database and data explorers find a column of a result with `/` and `n`, and
  `c` copies the command that prints what is shown.
- In both explorers `v` draws the fetched rows as a chart (a line over dates,
  bars per name, or counts per value, chosen from the selected column) and then
  as a summary of each column. It sends no request, and a result cut by a limit
  is labelled as partial.
- `s` on an AWS profile of the home screen browses S3 with it, and
  `kurama s3 --aws-profile PROFILE [TARGET]` does so from the command line,
  without an `[s3.*]` section. The result's `s3` is `null` then. An agent's run
  still needs a section.
- `b` in the S3 explorer goes to a bucket or prefix by its name, and a role that
  may not list the buckets is asked for one.
- In the database and data explorers the next statement can be typed while a request
  runs. Its rows wait on their tab.
- `Esc` stops a request in the API explorer and leads back to the form as it was;
  the box counts the seconds, and the screen follows a resize. The only way out was
  `q`, which left the explorer. The API may have received the request before that.
- The home screen stays live while a role is assumed or a console opens. It shows
  the seconds waited, `Esc` stops the request, closes a 1Password prompt it waits
  for and exports nothing, and the list can be moved, searched and left for
  another tab while a console opens.
- `Ctrl-K` on the home screen runs actions as well as going to places: `console
  dev`, `readonly dev`, `login github`, `open app.sqlite`, each with the key that
  does the same. Without a query it lists what was used last.
- Developers can skip DuckDB with `--no-default-features` or use
  `scripts/dev-analytics.sh` to link a prebuilt library. Standard builds
  still include file analytics.
- Experimental dynamically linked musl source builds select the matching
  DuckDB httpfs archive on x86_64 and aarch64.
- `kurama init bash` installs the export wrapper and offline completion in Bash.
  Use `--completion-only` for completion alone.
- `kurama config show` masks literal shared and named MCP tokens even when
  reading a file that needs correction.
- `kurama mcp --listen` accepts separate tokens and tool and resource
  lists in `[mcp.clients.NAME]`. Remove the shared `[mcp] token` before
  enabling named clients. Restart after removing a client or rotating a token.
- Named HTTP clients record a separate `mcp` dispatch decision in the audit
  log by default. Set `[audit] enabled = false` to disable recording.
- `kurama diagnose --sample` demonstrates linked and incomplete evidence
  and two policy refusals offline, without credentials or an audit entry.
- `kurama diagnose ARN --json` and the opt-in local MCP tool
  `diagnose_execution` report bounded evidence for one allowed Step Functions
  workflow. `[agent.step_functions]` binds the caller and role to the target.
  A failed read returns `DIAGNOSIS_FAILED` (exit 1).

- SSO profiles, with an `sso_session` or an `sso_start_url`, are shown as what
  they are. `kurama status` prints `sso account=111122223333 role=Admin` and how
  long the login lasts, `--json` has `"auth": "sso"`,
  `sso_account_id`, `sso_role_name` and the `session` value `expired`, and the
  home screen shows the same. A login that is missing or has ended is
  `needs_human`, and an agent's run or one without a terminal fails as
  `AWS_CREDENTIALS_MISSING` (exit 3); both name `kurama login NAME`, also for a role
  whose `source_profile` is an SSO profile.
- On Linux, `KURAMA_SESSION_STORE=kernel` keeps MFA sessions and OAuth tokens
  in the persistent keyring the kernel holds for your user: without a desktop,
  over SSH and for an agent. Each ends when it expires, a token with a refresh
  token at `kurama logout`, and all of them at a reboot or after three days
  without kurama. Every program of the same user can read them, and so can a container
  with the same user id that may use the keyring, which Docker's default seccomp
  profile refuses. `kurama login` and `status --ready` name the setting where
  nothing is kept.
- On Linux desktops, `KURAMA_SESSION_STORE=secret-service` opts into Secret
  Service storage for MFA sessions and OAuth tokens. Any other name is `ARGUMENT_INVALID` (exit code 2). macOS
  ignores the variable.
- `Tab` completes the file of `kurama api ./op` and `kurama db ./app`, and the
  workspaces of `kurama data`. Where a name from the configuration begins with the
  word, it is offered instead of files; `./` leads to the files. Your shell completes
  the path, so directories with a space in their name and `~` work, also for
  `kurama data`, where they did not. Open a new shell, or run the `eval` line of
  `kurama init` again, to get it.

### Changed

- **Breaking:** What a URL or a header in `config.toml` or on the command line may hold:
  - No URL of an `[api.*]` or `[auth.*]` and no TARGET holds a user name or password, and
    `base_url` no query or fragment.
  - A `Host` header beside a credential is set in `headers` of the `[api.<name>]`, not
    with `-H`.
  - A message about a URL, about `auth` of an `[api.*]`, or about `format`, `header`,
    `username` or `env_var` of an `[auth.*]` does not repeat the value.
  - `kurama config show` and the `--dry-run` of the commands that edit `config.toml` redact
    what stands before the `@` of a URL and the credential headers of an API.
- **Breaking:** `source.url` of `api --schema` is the origin of the URL, as in every
  message, and `schema_version` is 2.
- **Breaking:** An agent's `X-HTTP-Method-Override`, `X-HTTP-Method` and
  `X-Method-Override` are held to `allow_methods` of `[agent]`.
- A description fetched with `kurama api -k` is used by that run and not kept.
- **Breaking:** `kurama mcp` refuses an argument that the tool does not have, or of
  another type, and names it. It made the call without the argument, so a filter
  written as text (`"params": "{\"status\": \"sold\"}"`) answered the whole list. Every
  `inputSchema` says `additionalProperties: false`.
- **Breaking:** A value of a path parameter that leaves a part of the path empty
  (`-P id=`) or makes a `.` or `..` segment is refused. The request was that of another
  operation. A `?` or `#` in the value stays part of the path. Where the shorter path is
  meant, write it as TARGET.
- **Breaking:** A TARGET with a `#` is refused. What follows it was dropped in silence, as
  in `/search?q=C#`; write `%23`.
- **Breaking:** `kurama api` refuses a `multipart/...` body whose `Content-Type` has no
  `boundary`, with exit 2. It was sent, and no API can read it. The hint, the example of
  `--describe` and the command the explorer copies have the `-H` that names one; the
  explorer itself sends no such body.
- **Breaking:** `kurama api` sends an object for a query parameter in the `style` of the
  API description: `-P 'created={"gte":1}'` is `created[gte]=1` for `deepObject` and
  `gte=1` for `form`. It was JSON text whatever the style, with exit 0, and an API that
  ignores a filter it does not know answers the whole list. A JSON list is written the
  same way, `-P 'tags=["a","b"]'` as `tags=a&tags=b`, and several `-P` of one list are
  that list: `ids=1,2` without `explode`, `expand[]=a&expand[]=b` for `deepObject`.
  Numbers keep their spelling. A list or an object inside of either is refused, as no
  style has a form for one, and so are an empty one, a key given twice and a value that
  is no object where the parameter takes nothing else; the hint has the call to write
  instead. JSON goes out as it is typed where the description does not say object or
  array, and an object for a list of strings is one of its items. `--describe` and
  `--skill` show the JSON to type, `--describe --json` and `--schema` as
  `example_value`.
- **Breaking:** each value of a list for `kurama api -P` is held to the enum of the items
  before anything is sent. `-P status=new,old` is one item unless the description joins
  them with commas (`explode: false`), so write `-P 'status=["new","old"]'`.
- **Breaking:** a JSON list or object for a path or header parameter of `kurama api` that
  is one is refused: it went out as JSON text. Write `-P ids=1,2`.
- **Breaking:** a second `-P` for a path or header parameter of `kurama api` is refused
  before anything is sent. `-P id=1 -P id=2` called 1 and said nothing of 2. Where the
  operation has an `id` in the query too, the second value goes there; it could not be
  given, and a required one was not reported as missing. `--describe` and `--schema`
  list the parameters of the path first. A second `-P` for a GraphQL argument that is no
  list is refused too.
- In the explorer a value belongs to the row it was typed in, also where the operation
  has two parameters of one name. A command that lacks a required value is no longer
  copied; the form says which one it is.
- **Breaking:** a header parameter named `Authorization`, `Accept`, `Content-Type` or
  `Host` in an API description is no `-P` of the operation. `kurama api` asked for a
  required one, with exit 2, although the section has the credential and the URL the
  host. `-H` sets `Accept` and `Content-Type`.
- A Google Discovery parameter that is `repeated` is a list in `--describe` and
  `--schema`, and takes `-P 'ranges=["A1","B2"]'` as well as two `-P`.
- **Breaking:** `kurama db` runs a statement only with the number of parameters it takes.
  With too few SQLite took the rest for NULL and committed, and a MySQL change never
  ended and kept its locks; PostgreSQL ignored one too many. All are `DB_INVALID` (exit 2)
  now, with both numbers, and nothing is changed. A placeholder with a name, such as
  `:id`, is refused with the form that works, where it was "the database connection
  ended" or a syntax error.
- **Breaking:** a MySQL session of `kurama db` keeps the `sql_mode` and the time zone of
  its server. `a || b` is OR again, unless the server says otherwise: it joined two
  texts, so `DELETE ... WHERE status = 2 || status = 0` deleted every row. Use `CONCAT`
  to join. `NOW()` and a `TIMESTAMP` are in the time zone of the server and no longer in
  UTC.
- **Breaking:** `kurama db --execute` refuses `TRUNCATE`, and `CALL` on MySQL, under
  `max_affected_rows`, because nobody counts the rows they change. Use `DELETE` without
  `WHERE`, or the statements of the procedure.
- `kurama config set PATH VALUE` takes a string without quotes: `config set
  auth.pets.env_var PET_KEY`. What is TOML is read as before. An error names the key.
- **Breaking:** `kurama api --json` prints the body as JSON (a text as a string), as
  `--json` of every other command prints its answer, and `--include` (`-i`) prints
  `{status, headers, body}`. `--json` printed those three, so that beside `--jq` the
  filter read another document: `--json --jq length` was 3 and `--json --jq .name` was
  `null`. `--jq` filters the body now, and the three with `--include` alone.
  - What an API answered to a call that failed is on stdout with `--json`, also beside
    `--output PATH`, and with `--include`. Otherwise the hint says how to see it, and
    not to send a write again for it.
  - `--jq` on an empty body, such as of a DELETE, has no result. It was `JQ_ERROR`.
  - `--output PATH` can be used with `--json`.
- **Breaking:** `kurama api --pages N` answers with one JSON array: the items where each
  page is an array, otherwise the pages. `--jq` runs once, on all of it. It printed a
  line for each page and ran the filter on each, so `--jq length` was a number for each
  page and looked like an answer. A filter for pages that are objects begins with `.[]`
  now, as in `.[].items[]`. With `--include` there is one envelope, with the array as its
  `body`. Together the pages have the limit of one response.
  - The report on stderr says whether the list has the `items` or the `pages`
    (`list_of`), and `repeated` where the next page is one already fetched. It said
    `unsupported`. It quotes no `Link` and no value of a page any more.
  - **Breaking:** a page that is not JSON is `API_PAGE_UNUSABLE` (exit 1) and was a
    string.
- **Breaking:** `kurama api --pages` says `no_next` where the first page names no next
  one: it is the whole listing, or the API pages in another way. It said `unsupported`,
  which read like a failure.
- `--jq FILTER` works on every command with `--json`, which it implies: `audit`,
  `status`, `agent`, `config`, `s3` and the others had none.
  - **Breaking:** `data` and `db` print a line for each result, a string raw, as `api`
    does. They took a filter with one result alone and printed a string in quotes.
  - A filter that does not parse is `API_ARGUMENT_INVALID`, `DATA_INVALID` or the like
    (exit 2) with its reason, before anything is read, sent or written. `kurama api`
    sent the request first and said `JQ_ERROR` after it. `JQ_ERROR` (exit 1) is a
    filter that does not fit the JSON, also for `data` and `db`. It names the kinds of
    the values and quotes none.
  - `@tsv` and `@csv` write a row, as in `jq`. `--jq` on the body of an API prints a
    number with the digits the server wrote (`10.00`).
  - `-r` with `--jq` says that a string is raw already.
  - `halt` and `halt_error` in a filter are `JQ_ERROR`. They ended kurama itself, and
    the audit log had no entry of the call.
- A write to stdout that fails, such as to a file on a full disk, is `OUTPUT_FAILED`
  (exit 1) after the command went to its end. It was a panic and left no audit entry.
- A command that failed reports its own error, also where `--jq` does not fit the JSON
  it printed: `kurama api <API> /missing --include --jq '.body.items[]'` is
  `API_HTTP_ERROR`, not `JQ_ERROR`.
- **Breaking:** the JSON of `config`, `config check` and `preset --json` is one line, as
  that of the other commands.
- **Breaking:** `kurama agent` prints a first page that is short enough to be read whole:
  the rules, an example of each task and the topics. It printed the whole guide, of which
  a caller kept the first part. `kurama agent <TOPIC>` prints one chapter, the name of a
  command finds its own (`kurama agent exec`), and `kurama agent all` prints every page.
  - `kurama agent data --json`, `db` and `s3` replace `kurama agent --kind data --json`.
- **Breaking:** `header` of a `kind = "token"` source holds the key alone unless it is
  `Authorization`, which still holds `Bearer {token}`. `header = "X-Api-Key"` without a
  `format` sent `Bearer <key>` there, which a service refuses as a wrong key.
- A bad argument of `agent` and `audit` under `--json` is the JSON error document. Where
  an argument takes one of a few values, the document lists them, and it names an
  argument that is missing.
- **Breaking:** the numbers in the `rows` of `kurama db` and `kurama data` are JSON
  numbers, and the booleans of PostgreSQL and of `db --describe` are `true` and
  `false`, in `--json`, through `--jq` and in the answers of `kurama mcp`. They were
  strings, and in a filter a string is greater than any number: `select(.[1] > 500)`
  kept every row and exited 0. A number has every digit the database or the file
  gave, however long, as `rows` of `--jq '.rows'` has.
  - `NaN` and the infinities are strings, as JSON has no number for them, and a list, a
    struct or a map of `kurama data` is still its JSON in a string, with numbers in it.
    SQLite is read by value: digits stored as text are a string.
  - `columns[].encoding` of `kurama db` is there only as `base64`, for a column with
    binary cells; `text` is gone.
  - A `tonumber` in a filter still works. Without `--json` only the numbers in a list or
    a struct of `kurama data` change: `[1,2]`, no longer `["1","2"]`. An export is as it
    was.
- `kurama data` with one file has it as a table of its own name besides `data`:
  `kurama data orders.csv --query 'SELECT count(*) FROM orders'`. `--tables` lists
  both. A glob is the table `data` only.
- A table or a column that is not there is answered with the ones that are, at most
  ten: `no table "ordrs" in the sources (line 1, column 15); the tables are "data",
  "orders"; did you mean "orders"?`. That holds for `--query`, `--describe`,
  `--preview` and `--summary` of `kurama data`, for a table of a SQLite file in
  `kurama db`, and for the columns of its `--preview`. A syntax error lists the tables
  too, in the quotes that a file name such as `orders-2026` needs.
- **Breaking:** a command that Claude Code or Codex runs is an agent's run without
  `KURAMA_AGENT`. kurama knows it by what each sets on its commands,
  `CLAUDE_CODE_CHILD_SESSION` and `CODEX_THREAD_ID`. So the `[agent]` policy holds
  for it, and before it did not: an agent whose settings did not have the variable
  could do all that you can.
  - `kurama api` sends GET and HEAD alone. A GraphQL call is a POST, a query
    included: `[api.<name>.agent] allow_methods = ["GET", "POST"]` allows it.
  - `kurama exec` on an AWS profile gets ReadOnlyAccess, and is refused where there
    is no role to narrow (an IAM user, IAM Identity Center, a web identity).
    `kurama env`, which handed an agent all that the role may do, follows the same
    rule and takes `--confirm` too. A `credential_process = kurama env … --json` needs
    it in that line where an agent's tools may use the role's own permissions.
  - `db --commit` is refused. The audit log has each `api`, `exec`, `db` and `data`
    call, and each `env` now too.
  - What you agree to of these goes through with `--confirm`, and `[agent]` in
    config.toml widens the policy for every run (`allow_methods`,
    `exec_readonly = false`).
  - `console --no-browser`, `s3 --aws-profile` and what prints or removes a pasted key
    (`token`, `env`, `logout`) are refused and are yours to run.
  - `KURAMA_AGENT=0` before a command makes that run a person's again. In a terminal
    that an agent opened, each hint names the variable that marks it.
- kurama prints log lines only when asked (`RUST_LOG`, `[core] log_level`). Until now
  a failure at a terminal came after up to three `WARN` lines that said the same, and
  a run in a pipe printed `INFO` lines. What you have to know while a run goes on is a
  line of kurama: `# sessions and tokens are used for this run only: …`,
  `# AWS rejected the MFA code, waiting 12s for the next one`, a stored token or MFA
  session that cannot be read, a missing `op` or 1Password service account token.
  These are no log records any more; for the others set `RUST_LOG=kurama=info`.
- A `client_secret` written out in `config.toml` is `CONFIG_INVALID` with its line,
  as a `token` and a `password` were already. Name it with `op://`, `aws-secrets://`,
  `aws-ssm://` or `keychain://<name>`. The message does not show the value.
- An edit of `config.toml` leaves a file you made read-only alone and says so
  (`CONFIG_WRITE_FAILED`). It replaced the file where its directory let it.
- A refused `kurama diagnose` says whether `[agent.step_functions]` is missing, which
  of its keys does not fit, or that the ARN is of another state machine; one message
  stood for all of them. `kurama config check` finds a section that does not fit
  this user or its profile.
- `kurama config add` takes a table below a fixed one, such as
  `[agent.step_functions]` or `[mcp.clients.reader]`, into a file that has the fixed
  one. It refused them as already there.
- `kurama config add` takes an `[mcp]` without a `token`, such as the one in the
  README. It asked for a secret reference, and `config show` listed a token that was
  not there.
- `kurama preset setup` without a person at a terminal, when the token or client
  secret is all that is missing, is `SECRET_UNAVAILABLE` (exit 3) with the command
  to run in a terminal; it was `ARGUMENT_INVALID` (exit 2). Where a pasted key
  cannot be kept, it is as before.
- A section of `config.toml` whose name holds a control character, or another one that
  no terminal shows, is `CONFIG_INVALID`: it could change what a line about it says.
- `kurama preset setup` adds the scopes an `[auth.*]` it reuses lacks, in the same save,
  and the warning says that what uses it needs `kurama login` again. A second Google API
  needed a `kurama config set` of its own first. `--json` shows the changed lines in
  `changes`, a new field.
- `kurama preset setup` refuses (`ARGUMENT_INVALID`, exit 2) an input that would send the
  credential to another host, such as `site=https://acme.atlassian.net/` or
  `subdomain=acme.zendesk.com`, and a reference that is not whole, such as
  `op://<vault>/item/field` or `op://Private/item`. It wrote them. A character that no
  terminal shows is refused in any input.
- `kurama preset` tells you to paste a secret into 1Password. The `op item create` command
  it printed put the secret into the shell history and the process list. With `--auth-as`
  the item has that name; it was the one of the first account.
- Through an SSM tunnel `kurama db` verifies the server's certificate against the
  configured `host`, on PostgreSQL and MySQL. `tls = "verify-full"` was refused
  there; it is accepted and is the default, as on a direct connection. A section
  that says `verify-ca` or `disable`, as every tunnel had to until now, keeps that
  mode: remove the line to have the host verified. A certificate that does not
  carry `host` (a CNAME, an alias, an IP address) is then refused; set `host` to a
  name it carries, or keep `verify-ca` for a server you know under another name.
- A database certificate for another host names the expected host and has a hint
  that says which setting to change. The code is still `DB_UNREACHABLE` (exit 1);
  `retry` is `never`, which was `read_only_retry`.
- `kurama data` with `--header` or `--delimiter`, or a workspace source with
  `header` or `delimiter`, fails as `DATA_FAILED` (exit 1) when a leading line of
  the CSV (the first file of a glob) does not fit its columns, as it does for any
  other row. It left the line out. Remove the option to read the file without that
  line.
- The hint of `MFA_TOKEN_UNAVAILABLE` is `kurama login <profile>` in a
  terminal (the command itself with the session cache off), or setting up
  `[onepassword]`.
- A code typed on the home screen that AWS rejects is asked for again at once,
  and the dialog says so. It waited for the next 30-second window first.
- `kurama status` says `needs_human` for an MFA profile whose code no 1Password
  item has. It looked only at whether 1Password was on, which it is without a
  configuration, and said `will_prompt` in `--ready`. With the session cache off,
  `next_actions` is `kurama env <profile>`; `kurama login` refuses there.
- With 1Password off too, STS requests are signed for the region the selected
  profile gets, its own or that of `[default]`, and for that of its
  `source_profile` only without either. The `source_profile` came first.
- A profile that has a `source_profile` and no `role_arn` signs with its own
  keys, as in the AWS CLI. With 1Password off it signed with those of the other
  profile.
- `role_arn`, `source_profile` and the other settings that say where the
  credentials of a profile come from, and `region`, count in
  `~/.aws/credentials` too, before `~/.aws/config`, as in the AWS CLI. They were
  ignored there: such a role or SSO profile was taken for an IAM user, and `exec`
  could hand out the keys of its 1Password item.
- The AWS SDK assumes a role that only `~/.aws/credentials` names. No 1Password
  item signs for it any more, nor for a role in `~/.aws/config` whose
  `source_profile` names it. Where the keys are in 1Password alone, both stop with
  `AWS_CREDENTIALS_MISSING` (exit 3): move the role to `[profile NAME]` in
  `~/.aws/config`, and the item signs. The same move is needed where the role asks
  for MFA: `mfa_serial` does not count for a role the SDK assumes.
- The access key of a `source_profile` signs even where that profile has a role of
  its own, as in the AWS CLI. That role was assumed first, so a role that is its
  own `source_profile` was assumed twice, which AWS refuses unless the role trusts
  itself. Such a role without an access key, but with a `credential_process` or an
  SSO login, stops with exit 3.
- A profile that says twice where its credentials come from stops with exit 3 and
  names the settings: a role with a `source_profile` and a `credential_source`, a
  `credential_source` beside a token file, SSO settings or keys, and a role beside
  SSO settings that names no source.
- A profile of `~/.aws/config` that the AWS SDK drops, for a name with a space
  or another character it does not take or for quotation marks in its header
  (`[profile "web"]`), stops with exit 3 where the SDK is to get its credentials,
  and the message names the header. In a container or on an EC2 instance it got the
  keys of that one's role. A 1Password item still signs for an IAM user or a role
  of such a name. The access keys `~/.aws/credentials` has under the name still sign
  for a role whose `source_profile` names it, unless the dropped section has a token
  file, a `credential_source` or SSO settings.
- A role that AWS denies no longer costs the cached MFA session, which other
  roles still use. A code is asked for once, as the role may want a newer
  session (the dialog of the home screen says why), and without one the error is
  the denial, with `kurama login --force <profile>` as its hint.
- AWS access keys that are missing or cannot be read (a half-filled credentials
  file, an expired SSO sign-in, a `credential_process` that failed) fail as
  `AWS_CREDENTIALS_MISSING` (exit 3) with the profile whose keys they are, the
  reason and the commands to run. It was `STS_SERVICE_ERROR` (exit 1), carried
  the AWS SDK's Debug text, and was called a network error for a profile with a
  role. When AWS refuses to give the keys of a source role, the error is
  `STS_ACCESS_DENIED` (exit 4) with the answer. A role that signs with that of an
  EC2 instance (`credential_source`) fails so off one, where it was a network
  error, and its message names the setting.
- A role with a `web_identity_token_file` or a `credential_source`, in
  `~/.aws/config` or `~/.aws/credentials`, gets its credentials from that source
  alone, in one request of the AWS SDK. With
  1Password off it signed with the keys of `[default]`, with an item with those of
  1Password, and otherwise the role was assumed twice. The same holds for a role
  whose `source_profile` leads to such a profile. Its session lasts an hour,
  whatever `duration_seconds` says, `--readonly` is refused with the reason
  (`PROFILE_INVALID`, exit 2), and an agent's `exec` and `env` need `--confirm`. The
  request no longer goes through `[aws] sts_proxy`, which carried the AssumeRole
  kurama sent, so a policy that allows only the proxy's address refuses it.
  Such a role with `credential_source = Environment` stops with exit 3: kurama
  clears the AWS variables of its environment, as before. Without a
  `role_arn` it changes nothing: the 1Password item of an IAM user signs.
- `kurama status`, `status --ready`, `kurama login`, `api --dry-run`, the home
  screen and the run agree on whether anything signs for an AWS profile.
  `needs_human` of `status --json` is `true` too where neither the AWS files nor
  1Password has keys, and where a setting gives none: a token file that cannot be
  read, a container's `credential_source` outside one, SSO settings the AWS SDK
  refuses. For such a setting the run sends nothing and names it, and `api
  --dry-run` stops with the same error, unless an MFA session may be cached. Where
  only the keys are missing the dry run prints the plan: the role of an EC2
  instance may sign.
- No 1Password item signs for an SSO profile, or for a role that goes through
  one, and `kurama console` opens for it. It was taken for an IAM user, whose
  item came first and who has no console.
- AWS access keys that 1Password does not give fail as `SECRET_UNAVAILABLE`
  (exit 3) and say why. It was `STS_SERVICE_ERROR` (exit 1) without the reason.
- A command the home screen runs for a row (a login, an explorer) no longer ends
  kurama when it fails: its error and hint are shown on the tab it was run from.
  The home screen keeps the selected row, the search and the modes across it.
- A name only `~/.aws/credentials` has is an AWS profile, where it was
  `PROFILE_NOT_FOUND`. Its section says what it is, an IAM user, a role or an SSO
  profile, and no 1Password item signs for it. An `[auth.*]` of the same name goes
  first, and the profile is then not listed. `default` still signs with the item of
  `[onepassword]`, whichever file has it; its region there counts for every profile
  without one. A credentials file that cannot be read is a warning.
- `~/.aws/config` is read as the AWS CLI reads it: `[profile "work"]` in quotes is
  `work`, and a key counts in any letter case. Of `[default]` and
  `[profile default]` the second counts, as in the AWS SDK. It was one or the other
  by chance.
- The home screen, `kurama status` and tab completion agree on the profiles, and
  list `default` only when an AWS file has it or, where they name no profile,
  1Password has keys for it. Commands still take the name `default` on such a
  machine, but `kurama status default` is `PROFILE_NOT_FOUND`, and an
  `[auth.default]` is no longer refused there.
- `kurama status --ready` answers `ready: false` where nothing is configured, with
  a `hint` that says what to do first; `kurama status` says it on stderr. An AWS
  profile the AWS SDK finds no keys for, at the end of its `source_profile`s, is
  `needs_human` with `aws configure` or the reason, and one whose keys 1Password
  asks a person for is `will_prompt`. All were `ready`. For an `aws_profile` that
  names no profile the next action is `kurama status`, not `kurama config check`.
- An `[auth.*]` named like an AWS profile is refused with one message, and by
  `config add`, `config set` and `preset setup` with one hint, which names
  `--auth-as`. `preset setup --auth-as default` blamed `--set` where only 1Password
  has a `default`.
- `kurama config check` prints the origin of a description URL (`openapi`,
  `discovery`, `graphql`), as `location` in `--json` too: its path and query can
  be an access link. The errors that refuse such a setting no longer repeat it.
- API audit records omit concrete paths. OpenAPI operations can record an
  unexpanded `route`. Old `path` fields are ignored on read. Request previews,
  pagination summaries and API and OAuth errors no longer echo payloads or
  continuation URLs. The requested CLI response is unchanged.
- `kurama mcp --listen` requires one loopback Host and one authorization
  header. Configure the TLS proxy to send the upstream Host before upgrading.
  Request logs use fixed labels.
- Updated `aws-smithy-http` to 0.64.3 and `aws-smithy-runtime` to 1.17.1.
  The AWS SDK dependency tree no longer includes `pin-utils`.
- **Breaking:** `[core] log_level` is one of `off`, `error`, `warn`, `info`, `debug` and
  `trace` in lower case; anything else is `CONFIG_INVALID` with its line. A misspelled
  level was saved, called valid and ignored; `Debug` and `3` worked. `RUST_LOG` names the targets, as before.
- **Breaking:** a `[db.*]` or `[data.*]` that is called like a file, as `[db."app.db"]`
  or `[data."t.csv"]`, is `CONFIG_INVALID`. `kurama db app.db` is the file of that name,
  so nothing ever read the section. An `[api.*]` keeps such a name.

### Fixed

- `kurama api <API> --schema` carries what limits a value: `const` (as an `enum` of one),
  `format`, `pattern`, lengths, ranges, `readOnly`, `additionalProperties`, a
  `required` name that has no property, and any keyword kurama does not know. They were
  left out while `limitations` was empty, which the guide says means the document's own
  schema. Of two parts of an `allOf` that limit one value the tighter rule is kept, and
  what stands beside a `$ref` or a combinator is read too; the last part had won. What no
  one schema says, such as two patterns, is a limitation of the kind `keyword_not_read`.
  `anyOf: [X, null]` is `X` with `null` allowed and no longer a choice of two. The body
  that `--describe` prints has the `const` and every required name.
- `--describe`, `--schema` and `--skill` name every value of a `oneOf` or `anyOf` whose
  alternatives are a `const` or an `enum` each. They named those of the first as if they
  were all; where another alternative takes more, `--describe` and `--skill` name none.
- `kurama api <API> 'GET /path?filter={"a":1}'` is sent. A `{` in the query was read as a
  path template, with `API_OPERATION_NOT_FOUND`.
- An operation of an API description whose path has a `?` or a `#`, such as
  `/search?kind=a` or `/#Action=ListUsers`, is called with its query parameters. They
  went into the value of `kind`, or were not sent at all, with exit 0. The `{q}` of
  `/search?q={q}` is the query parameter `q`, not a second one.
- `kurama api <API> <OP> -P` takes a value of any type the parameter allows. It was
  held to the first alternative: `workflow_id` in GitHub's description, an integer or
  a string, refused `ci.yml` with "is not an integer".
- `kurama agent | head`, and any other command whose reader closes the pipe, ends with
  the exit code of the command. It ended with 101 and a panic. `kurama api --pages`
  fetches no further page then.
- A call the `[agent]` policy refuses says `the [agent] policy refuses this call: POST
  is not in allow_methods`, where the message was no sentence.
- `kurama db FILE --preview TABLE --columns NAME` with a column the SQLite table does
  not have returned the name itself as every cell and exited 0. It is `DB_REJECTED`
  (exit 4).
- A `~/` in `AWS_CONFIG_FILE` that the shell left alone, as in quotes, is your home
  directory, as the AWS CLI takes it. kurama found no profiles.
- An OAuth source whose client secret is read through an AWS profile that gives
  no credentials ended with `SECRET_FAILED` (exit 1) and the advice to check the
  network. It now ends with the code of the cause, as every other source does:
  `AWS_CREDENTIALS_MISSING` (exit 3) with the login to run,
  `MFA_TOKEN_UNAVAILABLE` (exit 3) or `STS_ACCESS_DENIED` (exit 4). A profile
  that does not exist is `PROFILE_NOT_FOUND`; it was `SECRET_INVALID`.
- `kurama db --execute` said that nothing was kept of a change that was stopped
  or reached too many rows. On MySQL a statement such as `CREATE TABLE` commits
  by itself; the message now says that the change was rolled back. A `COMMIT`
  that the server stopped, or that another process kept out of a SQLite file, was
  reported as one whose answer never arrived; the message now says what
  happened.
- A change to a SQLite file that was asked to stop while it waited to start, or
  during a short statement, went on and was committed. It is rolled back.
  `--timeout` is also how long such a call waits for a file that another process
  holds; it was `query_timeout_secs` of the section.
- A read stopped just as it started made the next read of the database explorer
  fail on PostgreSQL with 25P02.
- The audit log keeps the previous generation when several runs find the log full
  at once. The second one moved the new, nearly empty log over it.
- The audit log no longer holds the text an agent or an MCP client gave as an API
  or a database that is not in the configuration: the `target` is `ad-hoc`. The
  URL of a description a person opened is written without its query.
- `kurama mcp` on stdio says on stderr when the audit log cannot be written.
- The activity monitor shows `exit 143` whole.
- `kurama db` no longer reads the variables of libpq. On a direct PostgreSQL
  connection `PGHOSTADDR` replaced the `host` of the section without a word, and
  with `verify-ca` or `disable` the login went there. `PGSSLROOTCERT` added a
  trusted authority, `PGOPTIONS` changed the session, and `PGSSLCERT` without
  `PGSSLKEY` made every TLS connection fail. A client certificate from both of
  these, and `PGAPPNAME`, are not used any more either; a section has no key for
  them.
- Behind an SSM tunnel `kurama db` connected to `localhost`, so another local
  process listening on `[::1]` at the tunnel's port got the connection, and with
  `verify-ca` the login too if it had a certificate of any trusted authority. On
  PostgreSQL a `PGHOSTADDR` in the environment also replaced the tunnel. The
  connection now goes to `127.0.0.1`, where the plugin listens.
- An agent's operation that the policy refuses reads no secret and makes no
  call when the API description takes a credential (`openapi_auth`). It was
  looked up in a fetched description first. kurama decides from the cached one,
  or from a `METHOD /path` target; only an operation that has moved to a denied
  path is refused after the description was fetched again. An `operationId`
  that no cached description has is `API_SPEC_UNAVAILABLE` (exit 1). Its hint, and
  that of an operation refused by the cached description, names
  `kurama api <API> --ops --refresh-spec`, which an agent may run.
- An API description fetched with a credential is cached for the settings that
  fetched it: the `[auth.*]` section, or the name of the AWS profile. Another
  section with the same URL and another source read that copy, offline included.
  After a change behind the settings (a new `role_arn` under the same profile
  name, another 1Password account behind the same `op://` reference),
  `--refresh-spec` fetches it again. The files of the cache have mode 600. Each
  description is fetched again once, which deletes its old copy. The copies of
  URLs you no longer use stay directly in `~/.cache/kurama/openapi/`, readable by
  others: `rm ~/.cache/kurama/openapi/*.*` deletes them.
- `--dry-run` of a GraphQL operation fetches the schema of an API without a
  credential, as it does every public description. It failed with
  `API_SPEC_UNAVAILABLE` when no copy was cached.
- On Linux, `kurama login` says when the session or token it got is not kept
  after the command, why, and what to do, instead of `Logged in`; it still
  exits 0. `kurama status` shows `not kept` with the reason, and as JSON
  `"session"` / `"token": "not_kept"` with `not_kept_because`. `status --ready`
  and the hint of `OAUTH_LOGIN_REQUIRED` no longer ask for a `kurama login`
  alone where the next run would not find what it gets, and the hints of
  `SESSION_CACHE_ERROR` and `TOKEN_STORE_ERROR` name the Linux keyring in use
  instead of the macOS keychain. With `KURAMA_SESSION_STORE=secret-service`, a keyring
  that is locked, not running or not installed still makes `kurama login` exit
  3, and the reason is said; over SSH, for an agent and without a desktop it
  exits 0 now. `kurama logout` no longer says `Cleared` where there is no store
  or the keyring stayed locked, `api --dry-run --json` names the store the run
  would read, and the home screen offers no login whose token is not kept.
- `status --ready` no longer names `kurama env <profile>` as a next action of
  an `[api.*]` or `[db.*]` that goes through the profile, with the session
  cache off or where the Linux kernel refuses its keyring: kurama does not read the
  exported credentials back.
- On Linux, a token over the 8192 bytes `secret-tool` reads was cut and kept
  as one nothing could read; it is refused now. Reading a locked keyring opened
  an unlock dialog for 3 seconds for each entry, and one that was dismissed
  read as no session or token; it fails at once now. `KURAMA_AGENT=0` no longer
  counts as an agent's run for the keyring.
- `kurama data` says how many leading lines of a CSV were not read: `# 1 leading
  line of data not read: ...` on stderr, the same under the rows of the data
  explorer, and `skipped_lines` on the source in `meta.sources`, a new field of
  the result schema in `kurama agent data --json` that is absent when none
  were. DuckDB leaves out the lines at the head of a file that do not fit its
  columns; a count or a sum was short of them without a word. For a glob the
  number is about the first file, and the text says that the others may lose lines
  too.
- `kurama data` says when DuckDB takes `#` for the start of a comment in a CSV:
  `# "#" begins a comment in data: ...` on stderr, the same in the data explorer, and
  `guessed_comment` on the source in `meta.sources`, a new field of the result schema.
  Rows were missing, in the middle of a file too, and `a # b` was read as `a `, without
  a word.
- `kurama data --comment CHAR`, `comment` in a workspace source and in the request
  schema: the character that begins a comment in a CSV, or `''` for a file without
  comments.
- A CSV that does not open with the options of `kurama data` names them and what
  they take: `data cannot be read with delimiter "abcdef" (at most 4 bytes)`. It was
  `SQL must be one read-only SELECT` for a command without SQL, or `data operation
  failed` with exit code 1, depending on the operation; it is `DATA_INVALID` (exit
  code 2) now. A file that cannot be read stays `DATA_FAILED`.
- Without an item in `[onepassword]` (no configuration at all, for one), an
  MFA profile signs with the keys of its `source_profile`. The AWS SDK assumed
  the role on its own first, without a code, and the missing item was reported
  as `MFA_PROVIDER_FAILED`; it is `MFA_TOKEN_UNAVAILABLE` now (exit code 3).
- `[onepassword.mappings]` finds the item of the AWS keys by the name of the
  `source_profile` too, as README said. Only the selected profile's own name was
  looked up.
- The home screen no longer loses the first key pressed after an explorer ends.
- A screen is no longer shown half drawn on a terminal with synchronized updates.
- A screen ended by SIGTERM, SIGINT or SIGHUP leaves the terminal as it found it.
- After a crash inside a screen the shell shows what happened and where to report it.
  The message was lost with the screen, and only exit code 101 was left.
- Every screen that has a help names its key on the last row. On a narrow terminal
  another key gives way: on 80 columns a data file, a database table and an S3
  listing did not name it, and the answer of an API call did at no width.
- `q` and `Ctrl-C` end every screen within a second. A slow name lookup held
  the process until the system gave up on it, and the API explorer read no key
  while it loaded the description or sent a request.
- `Ctrl-C`, SIGTERM and SIGHUP end a command within about a second, with `op` and
  `session-manager-plugin`, and its audit entry is written. `kurama db` and
  `kurama data` ignored a SIGINT until 1Password had answered, and at the
  question for an MFA code reported `MFA_TOKEN_UNAVAILABLE`; the shell gets 130
  now. While a statement runs, `Ctrl-C` stops it and is reported as before.
- A run stopped while it refreshed a token stores the new one. An authorization
  server that replaces the refresh token refused the stored one from then on.
- A dialog over full-width text keeps its left border.
- `kurama diagnose` tells a throttled read (`DIAGNOSIS_THROTTLED`), an expired
  session (`DIAGNOSIS_SESSION_EXPIRED`) and a denied one (`DIAGNOSIS_DENIED`)
  apart, and a role that gives no session keeps its own code, such as
  `MFA_TOKEN_UNAVAILABLE` or `STS_ACCESS_DENIED`. All of them were
  `DIAGNOSIS_FAILED`.
- A refusal by STS is told by its error code. A denied role or user whose name
  holds `mfa` and `required` was reported as `STS_MFA_REQUIRED`, and asked for a
  code that changed nothing.
- An MFA profile whose long-term access key AWS rejects fails as
  `STS_INVALID_CREDENTIALS`. It was called a rejected MFA code, and waited for
  the next code to try again.
- A section of `~/.aws/config` with a comment after its header
  (`[profile prod] # live`), or with a header kurama cannot read
  (`[profile prod`), no longer gives its `role_arn` to the profile above it,
  whose name then assumed the other role.
- `[aws] sts_proxy` accepts internationalized and percent-encoded proxy
  host names with `socks5://` and `socks5h://` as it does with HTTP.
- The last row of a screen says what the keys do while a request runs, too. In
  the database, data and S3 explorers a form or a filter that is open reads the
  keys first: `Esc` closes it, and the next `Esc` stops the request. It stopped the
  request and left the form open.
- In the S3 explorer a search, a location or a level that is opened while a request
  runs stops that request and starts. It was refused until `Esc` had stopped the
  request.
- In these explorers an answer that arrives while a filter or a form is typed leaves
  the list in sight and says where it waits. On a narrow terminal it took the place of the
  list, and the filter went on reading the keys.
- `Ctrl-U`, `Ctrl-W`, `Ctrl-A` and `Ctrl-E` work in the filters of these explorers.
- `F1` opens the help in these explorers too, also while a statement is typed.
- `q`, `Esc` and `Enter` close the help or an error on every screen, `q` a list of
  requests too, and `q` quits where none is open. On the home screen and in the API
  explorer `q` quit from there, and what was typed into a form was lost.
- `kurama audit --watch` obeys `[tui] mouse = false`, and reports a configuration
  that does not load.
- The `external_id` of a role in `~/.aws/config` goes with its AssumeRole. It was
  ignored, so a role whose trust policy asks for one, as those in another
  company's account usually do, failed with `STS_ACCESS_DENIED`.
- `kurama db`: a statement or a listing on a server that is stopped right after
  it was started (`Esc`, Ctrl-C) is not sent any more; it ran to its end while the screen said
  `stopping…`. A server that never answers the cancel is waited for no longer than
  `connect_timeout_secs`, where neither `Esc` nor `--timeout` ended the wait.
- A cached MFA session signs no more for a profile that has no keys, or whose keys
  are those of a role. The cache goes by the `mfa_serial` alone, so a profile that
  names the device of an IAM user, but whose `source_profile` is an SSO profile or a
  role without an access key, failed with an empty cache and ran with the session
  another profile had left there. It now stops before the cache is read and before
  1Password or a person is asked for a code, with `AWS_CREDENTIALS_MISSING` (exit 3)
  and the setting to change. `status`, `--ready`, the home screen and `api --dry-run`
  say the same with a full and an empty cache. Remove the `mfa_serial`, or name a
  profile with the user's access key as the `source_profile`. Temporary keys in an AWS
  file are not told from a user's, so a cached session still signs for those.
- A key that is held no longer goes on after it is released: a screen that is slow to
  draw, such as a long audit log or a large answer, is drawn when no further key waits
  or a tenth of a second has passed.
- The API explorer no longer copies the whole answer for every key, and an answer at
  rest is not drawn again four times a second.
- The database and data explorers list the tables again with Enter when the first
  listing was stopped or failed. The pane said `Listing the tables…` until the end.
- The S3 explorer lists the buckets or a prefix again with Enter, too, when `Esc`
  stopped the list before it arrived or S3 refused it. It said that no bucket was
  listed, and no key asked again.
- The box of a cell says `cut; y copies all of it` where the value goes on, and `y`
  copies it there. A value of 65,535 lines was an empty box.
- Adding a provider waits for a console that is opening, as every other step does.
- A `q` in a text pasted as the MFA code no longer ends kurama. Esc leaves the
  question.
- A search in the S3 explorer that ended at its limit without a match says that more
  may exist, where it said that no key contains the text.
- A stored OAuth token stays when the server does not refresh it for a reason that says
  nothing against its refresh token, such as `temporarily_unavailable` or a client
  secret that is wrong. The run asked for a login (`OAUTH_LOGIN_REQUIRED`, exit 3) and,
  after an HTTP 401 of the API, deleted the token. It is `OAUTH_REJECTED` (exit 4) now,
  with a hint: to check `client_id` and `client_secret` where the server does not accept
  the client, else to run `kurama login <source> --force`. A `client_credentials` source
  gets a new token by itself, whatever the server answered to the refresh.
- An authorization server that is too busy to give a token (`temporarily_unavailable`,
  `server_error`, `slow_down`, HTTP 429 or 5xx) gives the hint to try again later, for
  a refresh and for a new token, and `retry` in the JSON error is `read_only_retry`.
- Parallel `kurama api` calls whose token the API rejected at the same moment refresh it
  once, as the README says. Each could refresh it again, and where the provider ends the
  earlier token with each refresh, some of them ended with `API_HTTP_ERROR` (HTTP 401).
- A command with a good stored token does not wait for a `kurama login --force` that
  a person has open in another terminal. It waited for up to five minutes.
- Of several commands of one MFA profile started together with no session cached, or one
  that AWS refuses, all but one or two ended with `STS_INVALID_MFA_TOKEN`: they read the
  same code from 1Password, and AWS takes a code once. They now use the session the
  first one stored.
- `kurama logout <source>` removes the token of a source whose `[auth.*]` section was
  removed, or has another `kind` now. It said that nothing was kept, and the token
  stayed. `kurama config remove` and `config set` name the command for it.
- `kurama logout` waits for a run that is just refreshing the token it removes. It said
  that the token was cleared, and that run stored the new one after it. It does not wait
  for a login that a person has open: the stored token goes at once.
- `kurama env`, `exec` and `console` end when AWS takes a request and does not answer
  it. An answer has 30 seconds to begin now, for each of the up to three tries of a
  request to STS; before, such a run never ended. The time a person takes to approve a read in
  1Password does not count.
- `MFA_PROVIDER_FAILED` names the 1Password item that has no one-time password, and
  repeats what `op` says of an account or a vault it did not find. Both errors said
  `MFA token not found for serial` and the ARN of the device.
- `kurama console` no longer sends AWS a `DurationSeconds` of twelve hours, which its
  sign-in request does not have. As before, the console lasts as long as the role
  credentials: an hour, or the `duration_seconds` of the profile.
- `kurama config unset` keeps a comment that is not the key's: only the lines right
  above the key go with it, and those right below the last key of a table that is
  removed whole. It deleted what is above a blank line too, the opening
  comment of the file included, which `config remove` kept.
- `kurama config check` and every command that saves a section follow the AWS profile
  inside an `aws-secrets://` or `aws-ssm://` reference, as they do an `aws_profile`,
  and name the key that has it. `config check` called such a file valid, and the run
  ended with `PROFILE_NOT_FOUND`.
- A source of a `[data.*]` with an `https://` path is refused because only local files
  and S3 are read. The message asked for a `root_dir`, which does not help.
- `kurama config set` of a key in no section names every section there is; it left out
  `[agent]`, `[audit]`, `[mcp]`, `[obsidian]` and `[tui]`, which it can set. `kurama
  inventory` and the hint for a key in the wrong section know `[mcp.clients.*]`.
- `kurama db`: a run always ends. A server that went silent, or that said it sent the
  stop and ran the statement on, held a change for ever, `--timeout` and Ctrl-C or not.
  After the stop it has `connect_timeout_secs` for the cancel and as long again for the
  statement, and a second Ctrl-C ends the wait at once.
- `kurama db --execute` that failed says in `meta.transaction.outcome` what the change
  left behind: its document is on stdout now, without `statements`, beside the error on
  stderr. `unknown` was documented and never printed. `not_committed` is new: the
  change was not committed, but the database did not confirm the rollback. A COMMIT whose
  answer is that the connection ended (SQLSTATE 08, 57P, 40003, or 2006 and 2013 of MySQL)
  is `unknown` too; it read as a refusal that kept nothing.
- `kurama db --execute --commit` whose returned rows were cut by `--max-rows` or
  `--max-result-bytes` says that the change was committed, and to read the rows with
  `--query`. It said to raise the bound to get the rest, which makes the change twice.
- `kurama db`: a read on a PostgreSQL or MySQL server reports the read-only transaction
  it ran in as `rolled_back`, not as `not_started`.
- `rows_affected` of an `--execute` is 0 on SQLite for a statement that changes no row,
  such as `CREATE INDEX`, `PRAGMA` or `SELECT`. It repeated the number of the change
  before it. Of a `SELECT` it is 0 on PostgreSQL and MySQL too, where it was the number of
  rows returned and counted against `--max-affected-rows`.
- `kurama db --execute` on MySQL shows the rows of a statement whose columns MySQL names
  only when it runs it, such as `CALL` or `ANALYZE TABLE nosuch`, whose error is one of
  those rows: it was dropped, and the run said nothing. `rows_affected` of a `CALL` is
  the number of its last statement, as in the `mysql` client.
- `kurama db` on MySQL shows the syntax error of a cast such as `id::text`, where it said
  that the statement has a placeholder that cannot be bound.
- `kurama db --describe` on PostgreSQL names a partitioned table that a column refers to
  once, and not each of its partitions too.
- `kurama db` reads a statement that it ran before with the columns its table has now. After
  an `ALTER TABLE` the same `SELECT` in one `--execute` ended the driver with a panic on
  SQLite, was refused by PostgreSQL (`0A000`), and left the new column out on MySQL.
- `kurama db` on SQLite ends when it has all the rows it may take. It waited for the row
  after them, with no deadline, which on a large table is the rest of the scan.
- `kurama db` no longer copies a value that is longer than what is left of
  `max_result_bytes`, and SQLite reads one row ahead and not 50. A cell of 200 MB took
  960 MB of memory and 8 seconds to be left out.
- `kurama db` on MySQL reads every text as text. A column with a `_bin` collation, and so
  the names of `SHOW TABLES` and `DESCRIBE`, came as base64; `CAST(x AS CHAR)`,
  `GROUP_CONCAT` and `doc->>'$.a'` were refused as a type kurama cannot read.
- `kurama db` on MySQL prints a zero date as `0000-00-00`, where it was `null`, and
  midnight with its time, where it was a date. A `TINYINT(1) UNSIGNED` over 127 is no
  longer negative.
- `kurama db` on MySQL answers `EXPLAIN`, `SHOW CREATE TABLE`, `SHOW PROCESSLIST`, `SHOW
  GRANTS` and `CHECKSUM TABLE`. They were refused as statements that return no rows, and
  `--execute` dropped their answer.
- `kurama db --describe` on PostgreSQL shows keys, references and defaults to a user who
  may only read, for whom there were none, and answers for a materialized view. A key of
  two columns refers to the right column of each. An array type is `integer[]` and an
  enum has its name; they were `ARRAY` and `USER-DEFINED`.
- `kurama db --describe orders` on a server describes the table a statement would read.
  It joined the columns of the tables of that name in every schema. A column in two
  foreign keys is one row that names both, on every engine.
- `kurama db --describe` on SQLite lists generated columns.
- `max_affected_rows` of `kurama db` counts every row a statement changes on PostgreSQL
  and SQLite, also through a `WITH`, a foreign key, a trigger or a function. It was held
  against the number the statement itself reports. Under such a bound a deferred trigger
  of PostgreSQL runs behind the last statement, and so in a `--rollback` too.

### Security

- `kurama audit` writes out what a terminal would obey in the names it lists. An
  agent could name a profile or a program with terminal escapes and so recolor, move
  or hide lines of the table a person reads. An `error[CODE]` line and its hint have
  no control characters either, whatever a name or the answer of a service holds.
  The same goes for progress lines, questions, `kurama status` and `config check`,
  and on a terminal for everything a command prints, such as the answer of `kurama
  api`; a pipe or a file still gets the exact bytes. The notation is that of JSON,
  `\u001b`, in the screens and tables too. The text output of `db`, `data` and `s3`,
  which already did so for control characters, now also writes out the ones that turn
  the direction of text; their `--json` is the same document.
- A secret written in `config.toml` where a table belongs (`env = "..."` in an
  `[auth.*]`), or pasted into a reference, was repeated by the message that refuses
  it. No message repeats such a value now.
- `kurama db --execute --rollback` could keep the change, also in an agent's run,
  where `--commit` needs a person's `--confirm`. All versions so far are
  affected.
  - A request with a `COMMIT` among its statements committed what stood before
    it. A statement that begins, ends or divides a transaction is now
    `DB_INVALID` (exit 2) before a connection is opened, with `--commit` too. A
    `/* */` comment in front of a statement has to move behind its first word.
  - On MySQL a statement the server commits by itself, such as `TRUNCATE`, did
    the same. With `--rollback` only statements that MySQL can roll back are
    accepted.
  - In a SQLite file `PRAGMA journal_mode`, or an `ATTACH` of the same file,
    left a part of a large change behind and could damage the file. Both are
    refused.
- On MySQL `max_affected_rows` did not hold for a statement after one that MySQL
  commits by itself: what it changed was kept although the call failed. `SET
  autocommit` did the same and is refused.
- With `allow_write = true` an `ATTACH` could write to a SQLite file that no
  section names.

## 0.5.0 - 2026-12-26

Published without binaries, by a fault of the release workflow. 0.5.1 has the same code.

## 0.4.1 - 2026-12-24

### Security

- A path in an OpenAPI description that does not start with `/`, such as
  `@other.example/x`, continued the host of a `base_url` without a path of its
  own. `kurama api` then sent the request, its token included, to that other
  host. Such a path now stays on the host of `base_url`. Affects 0.1.0 to 0.4.0
  for a description that someone else can write.
- The `[agent]` rules for paths hold for every page of `kurama api --pages`; a
  response could name a next page they refuse. They also hold for another
  spelling of a path that a server may route to the same place: `/%61dmin`,
  `//admin`, `/Admin`, `/admin;x` or an encoded `..`.
- `o` in the API explorer opens a documentation link only when it is an http(s)
  URL. A description could name a program or a file for `open` to start.

## 0.4.0 - 2026-12-20

### Added

- `[mcp] apis`, `databases` and `workspaces` name the `[api.*]`, `[db.*]`
  and `[data.*]` sections MCP tools reach. `ready` and `list_apis` list
  those sections only, and a call of another section, of a SQLite file by
  its path or of an ad-hoc `args.from` is refused before anything runs. A
  name no section has is `CONFIG_INVALID`.
- `[mcp] max_rows` and `max_result_bytes` hold the rows of a `query` or a
  `preview` of `query_db` / `query_data` whatever the request asks for: a
  larger limit is lowered, and rows past the limit are cut on the way out
  and reported as cut. Catalog answers (`tables`, `describe`, ...) are not
  counted.
  `max_result_bytes` also refuses a larger answer of any other tool. With
  `workspaces`, a `query_data` request sets only what to read and how
  much; the workspace's inputs, AWS profile and engine bounds stay its own.
- `kurama console <PROFILE> --no-browser` prints the sign-in URL on stdout
  and opens nothing, for a browser on another machine. For 15 minutes,
  whoever opens the URL is signed in with the role. An agent's run
  (`KURAMA_AGENT`) is refused it with `AGENT_POLICY_DENIED`.
- TUI: `o` on the AWS tab opens the selected role's AWS Console without
  exporting credentials to the shell, and stays on the profile list, so the
  next role is `↓` then `o`. A role in another AWS account opens only when
  multi-session support is turned on in the AWS Console. Back on the list
  (after `o`, or Esc on the success screen), the rows are read again, so a
  newly cached MFA session shows; the search and every tab's selection are
  kept.

### Changed

- `kurama mcp --listen` requires the list of sections each offered tool
  reaches: `[mcp] apis` for `list_apis`, `list_operations`,
  `describe_operation` and `call_api`, `databases` for `query_db`,
  `workspaces` for `query_data`. Add them before upgrading a running
  server, or it stops with `CONFIG_INVALID`. The stdio default is
  unchanged: every configured section.
- An MCP tool's answer holds the fields that tool is permitted, the same in
  its text and its `structuredContent`: `query_db` and `query_data` leave
  out the file, host, tunnel and AWS profile a query went through,
  `describe_operation` where the description was read from, `call_api` the
  response headers that carry a credential. A failure is kurama's error
  document as `{"error": {...}}`, also when the command printed an
  `error[CODE]:` line, and no other line of stderr. A query cut at a limit
  answers the rows it had together with that error, where it answered the
  error alone, and a `call_api` the API answered outside 2xx answers the
  response with the error beside it. The command line's own JSON is
  unchanged.
- `query_db` and `query_data` over MCP refuse `args.file` (a local file
  read as the statement) and a request whose `args` is not an object. A
  list of positions was read by the command and let a request slip its
  `export` past the tool's refusal.
- `kurama console` and the TUI no longer print the console sign-in URL on
  stderr or after the TUI ends: whoever opens that URL is signed in with the
  role, and a progress or error line gets pasted around. The URL goes to the
  browser only; when the browser does not open, `BROWSER_FAILED` and the
  TUI's error screen name the command that prints it. A script that read
  `# Console URL:` from stderr uses `--no-browser` and reads stdout.
- A released build always asks AWS for the console sign-in token:
  `KURAMA_FEDERATION_ENDPOINT`, which the tests use to reach a fake, is read
  only by a build with the `test-fakes` feature.
- Explorer history and favorites omit request bodies. Older entries open
  with a fresh template. Existing JSONL files are left untouched.
- Authenticated APIs require HTTPS outside loopback. Remove `-k` when
  sending credentials. Anonymous requests can still opt out of TLS checks.
- OpenID Connect discovery requires an exact `issuer` match, including any
  trailing slash.
- `kurama mcp --listen` requires a nonempty `[mcp] tools` list. The stdio
  default is unchanged.
- `kurama exec` drops an inherited `OP_SERVICE_ACCOUNT_TOKEN`. A source can
  still explicitly supply that variable.
- A stored OAuth token is used only by the configuration it was issued
  under: the `issuer` (or `token_url`), `client_id`, `grant_type` and
  `scopes` of its `[auth.*]` section. After one of them changes, the stored
  token is neither sent nor refreshed, and `kurama status` reports it as
  `none (other configuration)` (`missing` in the JSON). Tokens stored by an
  earlier kurama are treated the same way.
  After upgrading, run `kurama login <source>` once for each source whose
  grant needs a person; `client_credentials` sources get a new token on
  their own. Existing keychain entries are not deleted: a new token replaces
  the entry, or `kurama logout <source>` removes it.

- TUI: the header badge that `c` turns on is called `auto-open` (it was
  `console`), like its key hint.
- Logs: `RUST_LOG` reads comma-separated `target=level` directives
  (`kurama=debug,hyper=trace`), a bare level for every target, or a bare
  target for all of it, and nothing else: the span and field filters are
  gone, a line no longer carries the spans of the dependency it was written
  under, and what a dependency writes through the `log` crate is not shown. A
  directive whose level is not one is named on stderr with how to write it
  (`# ignoring the log directive ...`). The lines themselves, plain and
  `KURAMA_LOG_FORMAT=json`, are unchanged but for control characters. In a
  plain line every one but a tab, line breaks included, is spelled out
  (`\x1b`, `\n`) in the message and in a logged value; only the ones that
  start a terminal sequence were, and only in the message. In a JSON line DEL
  and the C1 controls are spelled out as well. Text from a remote side can
  neither drive the terminal nor start a line of its own.
- `kurama data` embeds DuckDB 2.0.1 (was 1.5.6), with its matching httpfs
  extension for S3 reads. A column that is only an untyped `NULL`
  (`SELECT NULL AS x`) reports `data_type` `Null` (it was `Int32`); its
  values are still `null`. Reading S3, DuckDB checks an object it has
  already read with a HEAD request instead of reading it again.
- serde_json 1.0.157 (RUSTSEC-2026-0649: a `RawValue` read from a `Map`
  skipped JSON validation; RUSTSEC-2026-0650: parsing a `Value` from crafted
  input could overflow the stack; both only in builds with the `raw_value`
  feature, which kurama does not build with. RUSTSEC-2026-0659: a `bool` map
  key could produce an error message that is not UTF-8).
- rustix 1.1.6 (RUSTSEC-2026-0486: the extended-attribute functions could
  mark unwritten bytes as initialized). The only crate here that calls them
  is `xattr`, a build dependency of the DuckDB build; kurama's own binary
  does not. serde 1.0.230 and pin-project-lite 0.2.19 replace releases that
  were yanked.

### Fixed

- `kurama data`: a TIMESTAMP WITH TIME ZONE value no longer ends the query in
  `DATA_FAILED` ("failed during cell conversion"); it is printed as the
  instant in UTC (`2024-06-30T15:00:00Z`). A TIME WITH TIME ZONE keeps its
  offset (`12:34:56+09:00`; the offset was dropped). `infinity` and
  `-infinity`, a year before -262143 or after 262142, and the time `24:00:00`
  are printed as values: the cell held the text `ERROR: Cast error: ...`, or,
  for an infinite timestamp in nanoseconds, the date of its largest number.
  Inside a nested type, an unsigned 128-bit integer is named `UHUGEINT` as it
  is at the top level (it was `Decimal128(38, 0)` followed by `metadata:
  {"kurama.duckdb.uhugeint": "true"}`).
- TUI: on the AWS tab, Esc clears a profile search that Enter kept, whether
  or not a profile matches it; it left the list filtered, or empty. While
  such a search is kept, the footer shows `Esc clear` and `/ edit`, on an
  80-column terminal too.

## 0.3.0 - 2026-12-02

### Added

- `[aws] sts_proxy`: a proxy for the STS requests kurama sends
  (GetSessionToken, and AssumeRole signed with the source keys or the MFA
  session), for an IAM policy that allows the source keys only from fixed
  source IPs. `http://` and `https://` name an HTTP proxy; `socks5h://` a
  SOCKS5 proxy that resolves the STS host name, and `socks5://` one that is
  handed the address kurama resolved. Nothing else goes through it, and the
  command `kurama exec` starts gets no proxy variable. A value that is not a
  host and an optional port is `CONFIG_INVALID` (exit 2); a proxy kurama
  cannot reach fails the run as `STS_SERVICE_ERROR` (exit 1) naming the key.
  `kurama inventory` reports it with the new kind `url`.

### Changed

- libsqlite3-sys 0.40.0, with sqlx 0.9.1 (RUSTSEC-2026-0459: the bundled C
  SQLite, CVE-2026-119375).
- url 2.5.9 (RUSTSEC-2026-0592: stack overflow in `Url::origin()` on nested
  `blob:` URLs).
- quinn-udp 0.5.16 (RUSTSEC-2026-0538: the receive loop could spin after a
  truncated datagram).

## 0.2.1 - 2026-10-27

### Changed

- ctutils 0.4.5 (RUSTSEC-2026-0385: non-constant-time comparisons), used by
  the HMAC behind SigV4 signing.
- The AWS SDK is built without SigV4a, which kurama never used: that drops
  crypto-bigint 0.5 (RUSTSEC-2026-0387, timing variability) and 17 other
  elliptic-curve crates.
- tokio 1.54.1 (RUSTSEC-2026-0386: `AsyncFd` constructors were unsound).

## 0.2.0 - 2026-10-22

### Added

- `[auth.<name>] kind = "secrets"`: a table `env` of variable name to secret
  reference that `kurama exec` reads into the environment of one command.
  `unset` clears every variable, and `status` lists the variable names only.
  `token`, `console`, `--readonly` and `env --json` are `KIND_UNSUPPORTED`
  for it; an `[api.*]` naming it is `CONFIG_INVALID`.
- `kurama preset setup <ID>` takes an API from nothing to a first answer:
  configure, check, credential, agent Skill and a first GET, each step
  reported as `done`, `planned`, `needs_action`, `failed` or `skipped` with
  the next command. A rerun resumes after the step that stopped.
- An AWS profile without `role_arn` is an IAM user profile: `exec` and `env`
  hand over its keys, or a GetSessionToken session when it has
  `mfa_serial` (cached like the role path). `status --json` has
  `"auth": "role" | "iam_user"`. `--readonly` on it is `PROFILE_INVALID`,
  `console` is `KIND_UNSUPPORTED`, and an agent's `exec` on it is
  `AGENT_POLICY_DENIED` unless `--confirm`.
- `kurama agent` has a recipe for finding why a Lambda function fails.

### Changed

- `kurama agent ready` is now `kurama status --ready` (JSON kind
  `status_ready`); the MCP `ready` tool runs it.
- `kurama completions zsh` is now `kurama init zsh --completion-only`.
- `kurama preset show` is now `preset setup --dry-run` and `preset add` is
  now `preset setup --offline`; `--open` is gone.
- `kurama env <auth source> --json` is `KIND_UNSUPPORTED`: `token --json` is
  the credential document. `env --json` on an AWS profile is unchanged.
- `KURAMA_AUTH_VAR` lists the exported variable names separated by spaces.
- Dependencies with RustSec advisories are updated: rustls 0.23.46,
  rustls-webpki 0.103.16 and webpki-roots / webpki-root-certs 1.0.10 (which
  no longer trust distrusted emSign intermediates), and the DuckDB build's
  zip 9.

### Fixed

- A profile whose name holds a space (`[profile payer369 ct]`) signs for its
  own region instead of failing with `Missing Region`.
- Resolved secrets and issued tokens print as `[REDACTED]` in `Debug` and
  `Display`.

## 0.1.2 - 2026-10-10

### Added

- `kurama mcp --listen` serves the same MCP tools over Streamable HTTP on
  the loopback address `[mcp] listen`, for a cloud agent behind a TLS front.
  `[mcp]` takes `listen`, `token` (a secret reference the client sends as a
  bearer token), `tools`, `call_timeout` and `max_concurrent_calls`; `tools`
  and `call_timeout` apply to stdio too. A server that cannot listen is
  `MCP_LISTEN_FAILED`.
- The MCP tool `call_api` takes `query`, percent-encoded onto the target.
- `kurama obsidian search|read|files [--json]` and the MCP tools
  `obsidian_search`, `obsidian_read` and `obsidian_files` read an Obsidian
  vault through the official Obsidian CLI, inside `[obsidian] allow_paths`
  only, and never write to it. `[obsidian]` takes `vault`, `allow_paths`,
  `cli_path`, `max_read_bytes` and `timeout`. New error codes:
  `OBSIDIAN_PATH_REFUSED` (exit 2), `OBSIDIAN_UNAVAILABLE` (exit 3) and
  `OBSIDIAN_FAILED`.

### Changed

- The `zendesk` preset gets a token through an OAuth client credentials grant
  (`--set client_id=... --set client_secret=... --set subdomain=...`) instead
  of an API token over HTTP Basic: Zendesk stops creating API tokens on
  2026-10-27 and rejects every one after 2027-04-30. A section an earlier
  `preset add` wrote keeps working until then.
- The next steps `preset show` / `preset add` print for a client credentials
  preset no longer ask for `kurama login`: the first `kurama api` call gets
  the token.
- `kurama data` embeds DuckDB 1.5.6 (was 1.5.5), with its matching httpfs
  extension for S3 reads.

## 0.1.1 - 2026-10-01

### Security

- rustls 0.23.45 fixes RUSTSEC-2026-0285 (TLS 1.3 handshake messages were
  accepted across encryption level boundaries), which affected every HTTPS
  connection kurama makes.

### Added

- Each release archive's build provenance ships as
  `kurama-<target>.sigstore.json` next to it, so
  `gh attestation verify <archive> --repo ynishimura/kurama --bundle <file>`
  checks a download without asking GitHub.

### Changed

- `kurama data` embeds DuckDB 1.5.5 (was 1.5.3), with its matching httpfs
  extension for S3 reads.

## 0.1.0 - 2026-09-28

The first public version. What it covers:

- AWS role switching into the current shell (`kurama env`), into one command
  (`kurama exec`) and into the AWS console (`kurama console`), with MFA codes
  from 1Password and MFA sessions cached in the macOS keychain.
- Credential sources for APIs: OAuth 2.0 / OpenID Connect grants
  (authorization code with PKCE, device code, client credentials) and issued
  API keys read from 1Password, AWS Secrets Manager or Parameter Store, sent
  as a bearer token, in a named header, over HTTP Basic or in a query
  parameter.
- `kurama api`: requests with those credentials or a SigV4 signature, `--jq`,
  pagination, a JSON envelope and `--dry-run` plans with every secret masked.
- An OpenAPI explorer: `--ops`, `--describe`, operations by name with `-P`,
  the explorer TUI and a generated Agent Skill per API.
- `kurama data` for local and S3 files through DuckDB, and `kurama db` for
  SQLite, PostgreSQL, MySQL and Aurora DSQL, read-only by default.
- `kurama config` and `kurama preset` to write the configuration, with
  presets for GitHub, Google, Linear, ElevenLabs, OpenAI, Slack, Contentful,
  Fireworks, Jira, Zendesk and Backlog.
- `kurama agent`: the contract a coding agent reads before it uses kurama.
- The TUI is drawn in 24-bit color from a traditional Japanese palette
  (lapis, dayflower blue, pale green-blue) with heavy frames; `NO_COLOR=1`
  removes the colors.
