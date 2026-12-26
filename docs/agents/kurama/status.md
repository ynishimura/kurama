## `kurama status --json`

One array with one object per AWS profile, `[auth.*]` source, `[api.*]`
profile, `[data.*]` workspace and `[s3.*]` connection. It is printed as a single line; it is wrapped here for reading:

```json
[{"name":"ops","kind":"aws","active":false,"auth":"role",
  "role_arn":"arn:aws:iam::123456789012:role/Ops","sso_account_id":null,
  "sso_role_name":null,"region":"ap-northeast-1",
  "mfa_serial":"arn:aws:iam::123456789012:mfa/me","external_id":null,"session":"valid",
  "logged_in":true,"expires_at":"2026-09-17T03:00:00Z","needs_human":false},
 {"name":"github","kind":"auth","auth_kind":"oauth","grant_type":"authorization_code",
  "header":null,"env_var":"GITHUB_TOKEN","env_vars":["GITHUB_TOKEN"],
  "active":false,"token":"valid","logged_in":true,"expires_at":"2026-09-17T03:00:00Z",
  "refreshable":false,"needs_human":false},
 {"name":"example","kind":"auth","auth_kind":"token","grant_type":null,
  "header":"X-API-Key","env_var":"EXAMPLE_TOKEN","env_vars":["EXAMPLE_TOKEN"],
  "active":false,"token":"not_checked","logged_in":false,"expires_at":null,
  "refreshable":false,"needs_human":false},
 {"name":"example-login","kind":"auth","auth_kind":"secrets","grant_type":null,
  "header":null,"env_var":null,"env_vars":["SITE_OTP","SITE_PASS","SITE_USER"],
  "active":false,"token":"not_checked","logged_in":false,"expires_at":null,
  "refreshable":false,"needs_human":false},
 {"name":"github","kind":"api","base_url":"https://api.github.com","description":"GitHub REST API",
  "auth":"github","auth_status":{"token":"valid","logged_in":true,"expires_at":"...",
  "refreshable":false,"needs_human":false},"aws_profile":null},
 {"name":"apigw-dev","kind":"api","base_url":"https://abc123.execute-api.ap-northeast-1.amazonaws.com/prod",
  "description":null,"auth":null,"auth_status":null,"aws_profile":"dev"}]
```

- The AWS profiles are those of `~/.aws/config` and `~/.aws/credentials`; the
  second file counts first for the region and for where the credentials come from,
  and the AWS SDK assumes a role only it names. No 1Password
  item signs for a name only the second has, and it is not listed where an
  `[auth.*]` has it. `default` signs with its 1Password item, if it has one, whichever file
  names it, and is listed for that item alone where there is no profile (by
  the settings; 1Password is not asked).
- `auth` (aws) is `role` (the role is assumed), `sso` (IAM Identity Center
  gives the role `sso_role_name` in `sso_account_id`, which are null for the
  others) or `iam_user` (none of them: the IAM user's own long-term keys, or
  with `mfa_serial` its MFA session, are the credentials). `role_arn` is null
  for all but `role`.
- `external_id` (aws) is the one kurama sends with the AssumeRole, or null; it is
  null for a role the AWS SDK assumes, too.
- `session` of an `sso` profile is its login to IAM Identity Center: `valid`,
  `expired` or `missing`, or `unusable` where the settings of the profile lead
  to no login. `expired` with `"needs_human":false` is renewed by
  the next run. Its token is never shown.
- `session` (aws) is `not_required` (no MFA), `valid`, `missing`, `stored_unreadable`,
  `unreadable` (keychain error), `cache_disabled`, `not_kept`, or `unusable` where a setting
  keeps every session from the profile, such as an `mfa_serial` where a role
  signs. `token` (auth) is `valid`,
  `expired`, `missing`, `stored_unreadable`, `unreadable`, `not_kept`, `stored` or
  `not_checked`;
  `refreshable` means an expired
  token can be refreshed without a person. `missing` is also what a token
  stored under another configuration of the source reports (its issuer,
  client, grant or scopes were edited since): no call uses it, and `status --ready` says so in `reason`.
- `stored_unreadable` is an entry in the keychain that macOS lets this build of
  kurama read only once a person allowed it, as after an upgrade. It is neither
  "not logged in" nor "expired", and when it ends is not known. Neither `status` nor
  your run can ask for it, so `logged_in` is false and your run goes on without it;
  where `needs_human` is true, ask the person for `kurama login <name>` in a terminal
  and Always Allow in the dialog. No new login is needed unless the old one ended.
- `auth_kind` is `oauth` (a grant issues the token, which is cached),
  `token` (a credential issued elsewhere, read from its secret store on every
  use) or `secrets` (several values for the environment of `exec`, each read
  from its secret store on every use). A `token` or `secrets` source reports
  `"token":"not_checked"` and never `"missing"`: `status` does not read
  secret stores, and there is nothing to log in to. The exception is a `token`
  source with a `keychain://` reference: `stored` when the key a person pasted
  is there, `missing`, `stored_unreadable` or `unreadable` otherwise, with `needs_human`. `grant_type`
  is null for
  both; `header` names the header a `token` source's credential is sent in
  and is null for the other kinds. `env_vars` lists the variables `env` /
  `exec` set; `env_var` is the one of an `oauth` or `token` source and null
  for `secrets`, which has several.
- `not_kept` (Linux) means that every run gets its own session or token and
  none finds the one of another run. `not_kept_because`, a field only such a
  row has, says why. No store was asked for: `not_opted_in` (a desktop whose
  keyring needs `KURAMA_SESSION_STORE=secret-service`) or
  `keyring_out_of_reach` (in an agent's run, over SSH, without a terminal
  on stdin, or without a desktop). The one asked for fails: `tool_missing`,
  `no_unlocked_keyring` (none runs, it is locked, or it does not answer),
  `kernel_keyring_refused` (as in a container with Docker's default seccomp
  profile) or `kernel_keyring_full`. `status --ready` says in `reason` what was found and what to do.
  **Your own runs read `keyring_out_of_reach`** until
  `KURAMA_SESSION_STORE=kernel` is in their environment, whatever the person's
  terminal reads: a `kurama login` alone changes nothing for you. The two
  `next_actions` are for the person, and your runs need the export too. With
  `kernel_keyring_refused` an AWS profile
  has `kurama env <profile>` as its next action, for the programs you run in
  that shell; kurama does not read those credentials back, so an API, a
  database or a grant has none, and the person runs the command itself. What
  needs nobody (`client_credentials`, 1Password with a service account) works
  as usual.
- `needs_human: true` means `exec`, `env`, `token` and `api` will stop your
  run with exit code 3. The `[agent]` policy is not part of the answer: it can
  refuse a source that is ready. For an AWS profile, either nothing signs for it, which no
  cached MFA session changes: `status --ready` has the `reason`, and in
  `next_actions` the command a person runs in a terminal, `kurama login
  <profile>` for a login that is missing or has ended. The role of an EC2
  instance is not seen: on one, a profile without keys that names neither a
  `credential_source` nor an `mfa_serial` says `true`, although the run works. No command mends a
  setting, `"session":"unusable"` among them: tell the person the `reason`.
  Or MFA is required and no 1Password item has the code, or `op`, the CLI of
  1Password, is not installed, which `status --ready` says and a person mends first; ask a person to run
  `kurama login <profile>` in a terminal, which asks for the code, or to set up
  `[onepassword]`. With `"session":"cache_disabled"` there is no session to
  keep and `kurama login` refuses: ask them to run the command itself. For an auth source: no usable token and the grant needs a browser or a code; ask a
  person to run `kurama login <source>` in a terminal, or with `not_kept` the
  `next_actions` of `status --ready` (the command itself where it has none).
  `client_credentials`
  and `auth_kind: "token"` / `"secrets"` sources have no login. Where keys or secrets
  are in 1Password and `op` is not installed, `false` is too good: `status --ready`
  looks for it. An API with `aws_profile` follows the AWS
  profile it names: read that profile's `needs_human`.
- `active: true` marks the profile (`KURAMA_AWS`) or source (`KURAMA_AUTH`)
  whose credentials the calling shell holds.
- An `s3` row is the `[s3.*]` as configured: `aws_profile`, `region`,
  `bucket`, `prefix`, `"connection_status":"not_checked"` and
  `"auth_status":null`. Neither the role nor the bucket is reached, so it
  says nothing about whether either answers; `kurama s3 <S3> --list` does.
- `--only <KIND>` keeps one kind of row, which is how to read the APIs
  without the AWS profiles first: `aws`, `auth`, `api`, `data` or `s3`.
  Databases are listed by `kurama status --kind db --json` instead.
- `status` calls neither AWS, nor 1Password, nor a token endpoint.

```sh
kurama status --only api --json
```

## `kurama status --ready --json`

One JSON document, one line, that says for every AWS profile, `[auth.*]`,
`[api.*]` and `[db.*]` whether a call through it goes through now, so a
person can be asked before the first exit code 3:

```json
{"schema_version":1,"kind":"status_ready","ready":false,"sources":[
 {"name":"ops","kind":"aws","state":"ready","reason":"MFA session valid for 11h 52m",
  "expires_at":"2026-09-17T03:00:00Z","next_actions":[]},
 {"name":"github","kind":"auth","state":"needs_human",
  "reason":"no token is stored; the authorization_code grant needs a person to log in",
  "expires_at":null,"next_actions":["kurama login github"]},
 {"name":"github","kind":"api","state":"needs_human",
  "reason":"through auth github: no token is stored; ...","expires_at":null,
  "next_actions":["kurama login github"]}]}
```

- `state` is `ready` (nobody is needed), `will_prompt` (1Password asks a
  person to approve a read first: no service account is configured, or
  macOS does not let this build of kurama read its token yet),
  `needs_human` (only a person can go on: your run exits 3 until one runs
  `next_actions`, `aws configure` where neither the AWS files nor 1Password
  has keys for the profile, `kurama login <name>` where the login of
  an SSO profile, or of the one a role goes through, is missing or has ended;
  with none, `reason` says what to change, or that
  no login helps and a person runs the command itself in a terminal, where it
  asks for an MFA code, or that the 1Password CLI is not installed; `kurama env
  <profile>`, where no session is kept, is
  for the programs of the shell it runs in, not for kurama) or
  `misconfigured` (the configuration names an AWS profile that does not
  exist; `next_actions` is `kurama status`, which lists those that do).
  `ready` at the top is `true` only when every source is.
- Where nothing at all is configured, `ready` is `false` and `hint`, absent
  otherwise, says what a person does first. `[data.*]` and `[s3.*]` sections
  are no sources here; `kurama status --json` lists them. The exit code is 0
  whatever `ready` says.
- Keys are judged by the AWS files as the AWS SDK reads them, along
  `source_profile` to the last one: the role of a container is seen by its
  variables (`AWS_CONTAINER_CREDENTIALS_*`), that of an EC2 instance is not.
  A `web_identity_token_file` that cannot be read is `needs_human`, and so are
  a `credential_source = Environment`, whose AWS keys kurama clears, SSO
  settings the SDK refuses (an `sso_region` beside an `sso_session`), and a
  section it drops for its header (`[profile "web"]`, `[profile my sso]`). A
  `credential_source = Ec2InstanceMetadata` is `ready` off an instance too, where
  `exec` exits 3. So is a `credential_process` that fails, and an SSO login AWS
  ended before the time its file names.
- An `[api.*]` or `[db.*]` is as ready as the least ready of what it goes
  through: its `[auth.*]`, its `aws_profile`, the references of its
  username and password, its IAM or tunnel profile.
- It reads what `status` reads and calls nothing: no STS, token endpoint,
  API, AWS secret store or 1Password. A secret is judged by the kind of its
  reference, never read, and no reference is printed. `--ready` takes no
  PROFILE, `--only` or `--kind`; without `--json` it is a tab-separated
  table with the same columns.
