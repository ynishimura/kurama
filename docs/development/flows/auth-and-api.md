# OAuth and API flow

How a PROFILE resolves to an AWS profile or an `[auth.*]` source and how `kurama api` sends the credential.

OAuth flow: `src/shell/cli/commands/source.rs` resolves a `<PROFILE>` to an
AWS profile or an `[auth.*]` source (one namespace; a shared name is
`CONFIG_INVALID`). `ApiRuntime` (`src/shell/api_runtime.rs`) runs
`src/workflows/oauth_token` through `src/shell/oauth_executor.rs` for
`login` / `token` / `env` / `exec` on an `oauth` source and for `api`;
`ApiRuntime::call` adds the bearer token and retries once after a 401
(`TokenMode::Replace` holds the rejected token: another one that is stored by
then was got by a run beside this one and is used without a refresh). A
`kind = "token"` source (`src/domain/types/token_source.rs`) has no grant
and no token store: `ApiRuntime::ensure_credential` reads its `token` reference
(`keychain://<name>` is a key a person pasted, `docs/development/flows/secrets.md`),
`with_credential_header` puts the value in the `header` the source names
through its `format`, and the request is sent once -- a retry would read
the same value again. `AuthSource` (`src/domain/types/auth_source.rs`) is
the enum every kind resolves to, so each verb matches on it once. A
`kind = "secrets"` source (`src/domain/types/secrets_source.rs`) holds
several references for the environment of `env` / `exec` and no request
credential: `AuthSource::request_auth` narrows to `RequestAuth` (the other
two kinds) for `token`, `api` and `ApiRuntime`, and an `[api.*]` that
names one is `CONFIG_INVALID` when the file is read. `call`
instead
signs the request with SigV4 when the `[api.*]` names an `aws_profile`
(service and region from `--service` / `--region`, the profile, the host,
then the AWS profile's region; the role credentials come from the same
AssumeRole executor as `env`). Ports: `HttpClient` (reqwest), `TokenStore`
(keychain service `kurama-token`), `SecretResolver` (every reference form).
A stored token carries the `TokenBinding` of the configuration that got it
(`OAuthClientConfig::binding`: the issuer or token endpoint, the client, the
grant and the sorted scopes). The workflow's `after_load` uses an entry only
when that binding is the current configuration's: any other entry is
neither reused nor refreshed, and the grant
starts over. `status` reads the same binding (`auth_status`), so it reports
no token where a call would find none. Nothing removes such an entry but a
new grant's store or `logout`.
`ensure_token` takes the lock of the source first. A run that finds it held
waits: a refresh is about to end the stored token, however good it looks. Once the
other run waits for a person, which the workflow says with a second lock
(`ProfileLock::mark_login`), it uses a good stored token instead. `logout` waits the
same way, or the refresh would store its token after the removal. Beside a login
that waits for a person the token goes at once, and one the person finishes later
stores a new one.
The workflow runs in a task of its own, with the lock: when
Ctrl-C or a key that leaves the screen drops the caller, the task stops where
it waits, but a refresh that was sent is awaited and its answer stored. The
server may have replaced the refresh token by then.
Discovery verifies the exact configured issuer before accepting the
endpoints and resolving secrets. API profiles with credentials require
HTTPS outside loopback. `ApiRuntime::call` checks the final URL, TLS policy
and known credential headers before resolving the credential for each call,
including authenticated descriptions and subsequent pages.

The files: `cargo xtask map api-client` and `cargo xtask map oauth`.
