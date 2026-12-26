# CLI flow

How a command line becomes effects, which subcommands answer agents in JSON, and where an error gets its code.

CLI flow: `src/shell/cli/args.rs` (clap) -> `parser.rs` (`CliCommand`) ->
`bootstrap.rs` (config, logging) -> `dispatch.rs` ->
`commands/*.rs` -> effects -> `cli/executor.rs` -> `src/shell/executor.rs`
(the only AssumeRole interpreter; the TUI calls it too) -> `src/adapters/*`.
Inherited `AWS_*` credentials are cleared at the SDK boundary, in
`src/adapters/aws/config_builder.rs`.
The region of an AWS profile and where its credentials come from are its section of
`~/.aws/config` with that of `~/.aws/credentials` laid over it, as the AWS CLI and
SDK read it (`parse_aws_profiles`); the test `kurama_reads_a_profile_as_the_sdk_does`
compares the two over a grid of settings. The rest counts in `~/.aws/config` alone.
`load_profiles` in `src/adapters/profile/manager.rs` returns them all, for an
`aws_profile`; `list_profiles`, for whatever shows profiles or takes a name of
config.toml too, leaves out what an `[auth.*]` is called.
How it turns into credentials is its `ProfileAuth`, decided by `read_auth` in
`src/adapters/profile/parser.rs`. Whose keys sign, and whether they can be had, is
`read_signing_keys` in `src/adapters/aws/sdk_files.rs`: a `SigningKeys`. Who signs is
decided from the profiles above alone: the item `OnePasswordConfig::keys_item`
names, unless a profile along `source_profile` has a source of its own
(`leads_to_own_source`). For the rest `find_keys` goes through the AWS files as the
AWS SDK reads them, to the login `src/adapters/aws/sso_cache.rs` reads from the
file the AWS tools share. Where the `source_profile` is a role itself, the role or
another, its access key signs (`read_source_key`): the SDK, handed that profile,
would assume its role first. A profile the SDK dropped has no keys, whoever else could
sign; only for a role that names it are those under its name in
`~/.aws/credentials` enough. `status`, `--ready`, the home screen, `kurama login`, `api --dry-run` and
`StsService` all read that one answer. `SigningKeys::lack` is what a person has to
do, `lack_for` what of it stops a run. That is in `Runtime::get_keys`, before the session cache is read. An SSO
login goes through `ensure_sso_login` (`src/shell/sso_login.rs`) there: valid, renewed, or a person signs in
(`src/adapters/aws/sso_oidc.rs`), which the home screen leaves to `kurama login` with `Handoff::SignIn`. It takes
the portal alone where there is no profile yet ([tui.md](tui.md)). A
session in the cache was got with other keys, those of another profile with the same
`mfa_serial`. An `mfa_serial` where a role signs is such a lack too
(`sdk_files::find_keys`), as STS gives a role no MFA session.
A profile without `role_arn` (`ProfileAuth::IamUser`) goes through the same
workflow and ends before AssumeRole: with `mfa_serial` its MFA session (cached
or fresh) is the credential, without it `ReadProfileKeys` reads the keys the
STS client signs with (`StsOperations::read_signing_keys`, no request).
A profile with a source of its own (`ProfileAuth::has_own_source`:
`web_identity_token_file`, `credential_source`, an SSO role, and a role that only
`~/.aws/credentials` names, whose other settings kurama does not read) takes the same
way: the SDK is handed the profile and gets the role itself, so
`ReadProfileKeys` reads what it got.
`dispatch.rs` refuses what needs a role of kurama's first: an agent's read-only `exec` and `env`
(`apply_agent_policy`, which also refuses an agent `console --no-browser`
on any profile) and `console` (`check_aws_profile`); the workflow
refuses `--readonly`.
`kurama login` on an AWS profile runs `src/workflows/mfa_login` through
`src/shell/mfa_login_executor.rs`, which shares the GetSessionToken and
TOTP-window helpers of `src/shell/executor.rs`.

An MFA code comes from `Runtime::mfa_sources`, asked in turn by `get_mfa_code`:
1Password, then the person at the terminal (`src/shell/mfa_prompt.rs`). The
next source is asked only when one has no code; an error ends the run. A code
carries its source into the workflow, whose `SentCode::after_rejection`
(`src/workflows/common.rs`) decides what a rejected one leads to: 1Password
gives the same code until the next 30-second window, so that is waited for
once. A person is asked again at once, for three codes in all; the question and
the dialog say why (`CODE_REJECTED`). A run beside this one may have sent the same
code and got a session for it, so after the wait, and once more after the last
rejected code, the run reads the cache again (`WithoutSession`), not with `--force`
or the cache off. It does not use the session AWS refused, as invalid or for this
role, which it knows by its access key id (`CacheAnswer::Refused`); an invalid one
is removed only while the cache still holds that one. Before a person is asked the
prompt reads the keys the request is signed with, so nobody types a code for a
request nothing can sign; `StsService` reads them once for both. The
prompt changes no terminal mode, so the terminal hands over one line per read
and the command `exec` starts finds the rest of stdin. It asks where `can_ask_a_person` in `src/shell/tui/terminal.rs`
says so (a terminal on stdin and stderr, no agent's run) and
`console::may_ask`: opening a screen takes the right to ask away for the rest
of the command, also on the way out, and the home screen gives it to the next
command it runs. The home screen has a dialog of its own (`tea/runtime.rs`
reads the keys before it), which hands the code to the workflow as
`input.mfa_token`.

The way out: `main` runs every command through `run_to_the_end`
(`src/shell/way_out.rs`), and nothing else ends the process but `exec`, which
turns it into the command. The runtime hears of a signal only when it next
waits, so a handler of kurama's own notes each one, and `give_signals_back`
looks right before exec(2): no command starts after a signal. SIGINT, SIGTERM
and SIGHUP drop the command's future where it waits, and that puts in order what
it holds: a guard's `Drop` gives the terminal back (with its echo, which
`key_prompt.rs` turns off for a pasted key, and without what was typed since),
removes temporary files and
ends `op` and `session-manager-plugin` (`kill_on_drop`); a child kurama is told
with SIGTERM, since it has programs of its own. What takes the network or
another thread to close goes to `finish_before_exit`
(`src/adapters/closing.rs`): the exit waits 0.7 seconds for all of it, such as a
Session Manager session, the task of a table screen, a scan that has a partial
export to remove, or a token refresh that was sent. Then the runtime is left
behind, blocking threads and all: a name lookup cannot be stopped. A stopped run
writes its audit entry with 128 + the signal and dies of the signal, so that a
shell loop around it ends too. A future that blocks its thread cannot be
dropped; after a second, or two where the terminal is in a mode of kurama's, the
process ends where it is, and the mode is put back first: crossterm knows how it
was, for a screen and for a question of `key_prompt.rs` alike.

A signal that kurama was started with as ignored (`nohup`) stays ignored, for
the command of `exec` as well. `catch_interrupts` takes SIGINT over for a
statement that `db` or `data` is running, which has to be stopped where it runs
and is reported as `DB_FAILED` or `DATA_FAILED`; until then Ctrl-C ends them as
it ends every command. `until_interrupted` takes it over for a command the home
screen left for, whose future it drops to return to the list. One that blocks its
thread, such as on a dialog of the keychain, ends once that is answered. A thread that
reads stdin has to stop by itself then, or it takes keys from the list: the one of
`src/shell/typed_input.rs` does, which the questions at the terminal read with. New work needs nothing of this unless it holds something
that `Drop` cannot close.

JSON clients: a subcommand that answers an agent with one JSON document on
stdout and one JSON error document on stderr is a `ClientKind`
(`src/shell/cli/client.rs`). That one table decides the `--kind` values of
`status`, which topics of `kurama agent` have a request contract, which subcommand `main.rs` lets answer its own usage
failures and with what code, and it carries what those subcommands share:
reading a `--request` file or stdin. The error document itself is
`src/shell/cli/client_error.rs`.
The other subcommands with `--json` have that error document under
`--json` / `--jq` but no request contract: they are `ErrorOnlyKind`, the
other half of `JsonErrorKind` in the same file, so `kurama agent <name> --json` prints their chapter, and
`main.rs` answers their usage failures only when JSON was asked for.
`CliCommand::contract`, one match over every command, says which runs
leave stderr to that document (their progress lines and logs are silenced
when stderr is not a terminal), which answer with one JSON document on
stdout, and which call the audit log records.

JSON on stdout: `json_args` defines `--json` and `--jq` together, and
`print_json` (`src/stdout.rs`) prints the document or what the filter makes of
it, so a new command has both by using them. A test finds a command that has one
option without the other; add the command to
`cli_jq_filters_the_json_of_every_command`, which runs them.
The filter compiles while the arguments are parsed, and runs in a process of
its own (`filter_json` in `adapters/jq_process.rs`), which is kurama with the
hidden argument `__jq`: what goes wrong in a filter is `JQ_ERROR` of a kurama that
still has its last steps to take. `api` alone filters
something else, the body, in `result_lines`. Once a reader closes the pipe
(`| head`), `src/stdout.rs` drops the rest and the command goes on to its end. So it
does after a write that failed, which `run` then returns as the error. A command that
prints a document and fails returns its failure, never the filter's.

Errors: `src/shell/cli/error_code.rs` maps the typed error chain to
`error[CODE]` and an exit code. `rg -n <CODE> src tests` lands on the
classification arm and the scenario that pins it; `tests/architecture/`
fails for a code that no scenario expects.

## Linux Secret Service verification

The opt-in backend stores MFA and OAuth JSON under separate service names.
Secret Service attributes (service and account names) are metadata. Only the
password field carries the credential. The 1Password service account token
continues to come from the environment on Linux.

`choose_store()` in `src/adapters/credential_store/` decides once per process
which store keeps sessions and tokens, or why none does (`NotKept`). The reason
owns its words: what a person reads, the next step, the commands an agent hands
over, and whether it is a failure (exit 3 for `login`) or how the run is meant
to be. `login`, `logout`, `status`, the home screen, `api --dry-run` and the
hints only ask. A new store is a variant of `Store`, an adapter file, and its
own reasons. One of them ends the run before it starts, as exit 2: a name in
`KURAMA_SESSION_STORE` that is not a store.

`decide_store` takes its arguments, so it runs on every system. A scenario with
`[fakes] linux_store = "works"` gets the answer of a Linux machine for its own
environment; `"missing"` is a tool that is not there or a kernel that refuses
its keyring, `"fails"` a tool that does not work, `"fails-to-read"` one whose
keyring was unlocked late, and `"full"` a kernel keyring without room.

`secret-tool` exits 1 whatever failed, and kurama does not match its English
text: no bus, no keyring service, no collection and a locked one are one reason
(`NoUnlockedKeyring`). `lookup` and `clear` also exit 1, without a word, both
for no entry and for a locked one, after a dialog. kurama reads with `search`
instead, which opens none and prints a locked entry without its value.

To test the adapter against the real tool, on Linux with `libsecret-tools`,
`gnome-keyring` and `dbus`, start a **disposable** keyring on a bus of its own:

```sh
d=$(mktemp -d)
XDG_DATA_HOME=$d XDG_RUNTIME_DIR=$d dbus-run-session -- sh -c '
  printf disposable | gnome-keyring-daemon --unlock --components=secrets
  cargo test --locked --lib secret_service_round_trip -- --ignored'
```

This uses test entries only. It exercises lookup, replacement, isolation of
the two services, deletion, repeated deletion and each of them on the keyring
it locks at the end. The default unit suite checks availability and malformed
data without contacting a session bus.

## Linux kernel keyring

`src/adapters/kernel_keyring.rs` keeps one key of the type `user` per entry in
the persistent keyring of the user, through the crate `linux-keyutils`, which
holds the system calls and their `unsafe`. There is no larger type to use: the
kernel of Ubuntu 24.04 has no `big_key`.

`kernel_keyring_round_trip` uses the real keyring in every `cargo test` on
Linux, a second process included. In a container with Docker's default seccomp
profile it prints that it tested nothing; with `CI` set, as on the Linux
runners, that is a failure.

What a key grants, seen on Linux 6.8 on 2026-12-24. The permissions are the
possessor's only (`0x3f000000`), and a process possesses what it reaches from a
keyring it has linked:

| Who asks | Answer |
| --- | --- |
| another process of the user, with the id of the key | permission denied; `/proc/keys` does not list it |
| the same process after `keyctl get_persistent @s` | the value |
| another user, by id or for the user's keyring | permission denied |
| root, after linking the user's keyring | the value |
| a container with Docker's default seccomp profile | operation not permitted, for every call |
| a container without it, with the same user id | the value, of the host and of other containers too |

So the permissions keep the names out of `/proc/keys` and other users out. They
are no wall between programs of one user. That is why an agent's run may use
this store: refusing it there would keep nothing from an agent that runs as the
same user, there is no dialog to wait for, and on macOS an agent reads the
keychain too. The person decides by setting the variable.

An entry ends at the end of its credential, one with a refresh token at none
that is known. An idle keyring ends `kernel.keys.persistent_keyring_expiry`
seconds after its last use (three days, and up to five minutes until the kernel
collects it). For a moment after `kurama logout` a search finds the key revoked
(EKEYREVOKED), which counts as absent.

The quota of a user is 20000 bytes and 200 keys (`kernel.keys.maxbytes`,
`kernel.keys.maxkeys`), for the keys of every program together. A value that
does not fit is not kept, and neither is the one it was to replace: that is out
of date, and a spent refresh token would be sent again. Opening the keyring
takes nine bytes of the quota: with fewer left every command reads
`kernel_keyring_full`, `logout` included, until another program frees some or
root raises the limit.
