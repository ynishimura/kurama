# CLI flow

How a command line becomes effects, which subcommands answer agents in JSON, and where an error gets its code.

CLI flow: `src/shell/cli/args.rs` (clap) -> `parser.rs` (`CliCommand`) ->
`bootstrap.rs` (config, logging) -> `dispatch.rs` ->
`commands/*.rs` -> effects -> `cli/executor.rs` -> `src/shell/executor.rs`
(the only AssumeRole interpreter; the TUI calls it too) -> `src/adapters/*`.
Inherited `AWS_*` credentials are cleared at the SDK boundary, in
`src/adapters/aws/config_builder.rs`.
What an AWS profile is comes from `~/.aws/config`; `~/.aws/credentials` adds
the names only it has, as IAM users with their own keys and region
(`parse_aws_profiles`).
`load_profiles` in `src/adapters/profile/manager.rs` returns them all, for an
`aws_profile`; `list_profiles`, for whatever shows profiles or takes a name of
config.toml too, leaves out what an `[auth.*]` is called.
Whose keys sign is `OnePasswordConfig::signer`, for the run and for `status
--ready`, which asks `src/adapters/aws/sdk_files.rs` whether the SDK finds them.
A profile without `role_arn` (`ProfileAuth::IamUser`) goes through the same
workflow and ends before AssumeRole: with `mfa_serial` its MFA session (cached
or fresh) is the credential, without it `ReadProfileKeys` reads the keys the
STS client signs with (`StsOperations::read_signing_keys`, no request).
`dispatch.rs` refuses what needs a role first: an agent's read-only `exec`
(`apply_agent_policy`, which also refuses an agent `console --no-browser`
on any profile) and `console` (`check_iam_user_profile`); the workflow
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
once, while a person is asked again at once, for three codes in all; the
question and the dialog say why (`CODE_REJECTED`). Before a person is asked the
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
turns it into the command. SIGINT, SIGTERM and SIGHUP drop the command's future
where it waits, and that puts in order what it holds: a guard's `Drop` gives the
terminal back, removes temporary files and ends `op` and
`session-manager-plugin` (`kill_on_drop`); a child kurama is told with SIGTERM,
since it has programs of its own. What takes the network or another thread to
close goes to `finish_before_exit` (`src/adapters/closing.rs`): the exit waits
0.7 seconds for all of it, a Session Manager session or the task of a table
screen. Then the runtime is left behind, blocking threads and all: a name lookup
cannot be stopped. A stopped run writes its audit entry with 128 + the signal and
dies of the signal, so that a shell loop around it ends too. A future that blocks
its thread cannot be dropped; after a second the process ends where it is.
A signal that kurama was started with as ignored (`nohup`) stays ignored, for the
command of `exec` as well. `catch_interrupts` takes SIGINT over for a statement
that `db` or `data` is running, which has to be stopped where it runs and is
reported as `DB_FAILED` or `DATA_FAILED`; until then Ctrl-C ends them as it ends
every command. New work needs nothing of this unless it holds something that
`Drop` cannot close.

JSON clients: a subcommand that answers an agent with one JSON document on
stdout and one JSON error document on stderr is a `ClientKind`
(`src/shell/cli/client.rs`). That one table decides the `--kind` values of
`agent` and `status`, which subcommand `main.rs` lets answer its own usage
failures and with what code, and it carries what those subcommands share:
reading a `--request` file or stdin, and projecting the envelope with
`--jq`. The error document itself is `src/shell/cli/client_error.rs`.
`api`, `status`, `env` and `token` have that error document under
`--json` / `--jq` but no request contract: they are `ErrorOnlyKind`, the
other half of `JsonErrorKind` in the same file, so `agent --kind` cannot list them, and
`main.rs` answers their usage failures only when JSON was asked for.
`CliCommand::contract`, one match over every command, says which runs
leave stderr to that document (their progress lines and logs are silenced
when stderr is not a terminal), which answer with one JSON document on
stdout, and which call the audit log records.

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
own reasons.

`decide_store` takes its arguments, so it runs on every system. A scenario with
`[fakes] secret_tool = "works"` gets the answer of a Linux machine for its own
environment; `"missing"` and `"fails"` are a tool that is not there and one
that does not work, `"fails-to-read"` one whose keyring was unlocked late.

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
