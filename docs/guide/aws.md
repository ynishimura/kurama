# AWS sessions

[Guide](README.md) · [日本語](aws.ja.md)

How kurama gets and keeps an MFA session for your AWS roles, what macOS asks about the
keychain, and how to send STS through a proxy.

## MFA Session Cache

On macOS, kurama stores `GetSessionToken` credentials in the login keychain
under the service `kurama-session`, keyed by the MFA device ARN. Every
profile that uses that device reuses the session for its `AssumeRole` calls,
with no further TOTP lookup. A session lasts 12 hours by default, and one
with a minute or less remaining is refreshed. Only the final role
credentials reach the JSON output or the shell export script.

A device belongs to an IAM user, and AWS gives a role no MFA session. So where a
role signs for a profile with an `mfa_serial`, as its `source_profile` is an SSO
profile or a role without an access key, kurama stops before it reads the cache and
names the setting: remove the `mfa_serial`, or name a profile with the user's access
key. A session is not used either where the AWS files and 1Password have no keys for
the profile. Temporary keys that another tool wrote to an AWS file are not told from
a user's: AWS gives them no new session, but a cached one is still used.

The code for a new session comes from the 1Password item. When no item holds
it, a command run in a terminal asks for it:

```text
$ kurama exec dev -- aws s3 ls
MFA code for arn:aws:iam::123456789012:mfa/me: 123 456
```

The question is on stderr and only that line is read, so
`eval "$(kurama env dev)"` works and the command `exec` starts gets the rest
of stdin. An empty line or `Ctrl-C` ends the run. The AWS keys are read first,
and a run that cannot get them (an item holds them and `op` is not installed)
ends without asking. `kurama api` asks for a request on the command line; its
explorer opens without the role. Nothing is asked when stdin or stderr is not a
terminal, in an agent's run, or once an explorer was opened:
the request ends with `MFA_TOKEN_UNAVAILABLE` (exit code 3).

```bash
# Get the session up front, for example before starting an agent that runs
# `kurama exec` without a terminal. Nothing is requested while it is valid.
kurama login ops

# Remove cached sessions for every distinct MFA device in the AWS profiles.
# This also works when session_cache.enabled is false.
kurama logout --all
```

`kurama logout --all` also removes local OAuth tokens for configured
OAuth sources. With the zsh integration, use `kurama unset` in each shell
that received credentials. Logging out leaves existing exports and running
children unchanged. For one command, prefer `kurama exec` with a role
limited to the task. The child receives the credentials, so use a trusted
command.

### Cache behavior, lifetime, and retries

Set `[aws.session_cache] enabled = false` to call AssumeRole with MFA
directly every time; `kurama login` then has nothing to keep and refuses. A
missing entry or a keychain error gets a fresh MFA session, and a failed cache
write does not stop the role assumption. On Linux, sessions are cached only with
`KURAMA_SESSION_STORE` ([Requirements](install.md#requirements)).

A cached session that STS rejects is refreshed once. When AWS denies the role to
it, a new session is tried once too, as a role may ask for a recent one; the
cached one stays for other roles until a new one replaces it, and without a
code the error is the denial. If STS rejects a code from 1Password on either path, kurama
waits for the next 30-second window (plus one second of slack), fetches a new
code and retries once. Commands started together read the same code, which AWS
takes once: the others read the cache again after the wait and use the session
the first one stored (`kurama login --force` does not). A code you typed is
asked for again at once, and the question says that AWS did not accept it, up to
three codes in all; AWS takes each code only once, so wait for one you have not
used. Cache-hit and wait messages go to stderr, so JSON on stdout stays clean.

Cached credentials are MFA-authenticated IAM user credentials, so they can
assume any role that user can. Their lifetime is separate from the role
session duration. Clearing the keychain entry removes only the local copy;
it does not revoke sessions AWS has already issued.

### Keychain prompts and unattended use

macOS asks for keychain access the first time a binary uses an entry: a command
that needs it, or Enter on its row in `kurama`, and for that entry alone. The list
of the home screen and `kurama status` ask for nothing. They show such an entry as
`stored, macOS asks`, which is neither "not logged in" nor "expired": when the login
ends is known once you allowed it. Choose **Always Allow**; **Allow** is for one
read, and the next one asks again. Refusing is safe for sessions and tokens: there the keychain
is only a cache, and kurama fetches again what it cannot read. A key you pasted is
no cache. A run that cannot read it stops with `SECRET_UNAVAILABLE` (exit code 3)
and never replaces it: allow kurama in a terminal, or paste a new key with
`kurama login <source> --force`. A release binary is
ad-hoc signed, so each upgrade asks once more per entry. A build from source
installed with `cargo xtask install-signed` is signed with a local
code-signing identity instead, and
[the setup guide](../development/setup.md#keychain-prompts) has the
one-time certificate steps. `cargo install` replaces that signature.

Headless runs, an agent's runs also in a terminal, and the lists above turn off keychain
interaction while reading the cache. A locked keychain, or an entry that needs approval, then returns an error
instead of waiting on a dialog. Before unattended use, unlock the keychain
and authorize the binary interactively. The keychain adapter reads and writes
generic passwords in the login keychain through Keychain Services.

## STS through a proxy

An IAM policy can deny the source keys every action unless the request
comes from an allowed IP address (`aws:SourceIp`). Name a proxy that leaves
from that address, and every STS request kurama itself sends goes through
it:

```toml
[aws]
sts_proxy = "socks5h://proxy.example.com:1080"   # or "http://127.0.0.1:8118"
```

- Which requests: GetSessionToken, and AssumeRole signed with either the
  long-term keys or the MFA session. What the role credentials do afterwards
  is not restricted by such a policy, and kurama sends nothing else through
  the proxy: S3, Systems Manager, Secrets Manager, console federation, OAuth,
  `[api.*]`, 1Password and databases connect as before, and the command
  `kurama exec` starts gets no proxy variable.
- Not the requests of the AWS SDK: it assumes the role of a profile with a
  `web_identity_token_file` or a `credential_source` itself, and a role that only
  `~/.aws/credentials` names, from this machine's own address, so a trust policy that allows only the proxy's address
  refuses it. IAM Identity Center is asked for the role of an SSO profile
  directly too.
- Schemes: `http://` and `https://` name an HTTP proxy, which kurama asks to
  CONNECT. `socks5h://` names a SOCKS5 proxy that resolves the STS host name
  itself; `socks5://` one that is handed the address kurama resolved. A SOCKS
  URL without a port uses 1080. Proxy host names accept percent encoding
  and internationalized names (IDNA) across all four schemes.
- The value is checked when config.toml is read: a URL of a host and an
  optional port, with nothing after the port but an optional trailing `/`,
  and no user name or password, because no secret belongs in the file and
  kurama sends no proxy credentials. Any other value, including a host name
  that is not an address such as an unfilled `{host}` placeholder, is
  `CONFIG_INVALID` (exit 2) naming its line, and `kurama config check`
  lists it. The value is not dialed until STS is called.
- A proxy kurama cannot reach fails the run as `STS_SERVICE_ERROR` (exit 1),
  with a message naming `[aws] sts_proxy` and the proxy.
- Without the key, STS is called as before. kurama does not fill it in from
  `HTTPS_PROXY` or `ALL_PROXY`.
