# Secret references

How a configured secret reference is parsed, resolved once per process and classified when it fails.

Secret references: a configured secret (`[auth.*] client_secret`,
`[auth.*] token`, `[db.*]
username` and `password`) is one string, parsed once at deserialization by
`src/domain/types/secret_ref.rs` -- `op://`, `aws-secrets://`, `aws-ssm://`,
`keychain://`, and anything else is `CONFIG_INVALID` with its line (a `[db.*]
username` may also be the name itself, `DbUser`). One `SecretResolver`
implementation (`src/adapters/secret_resolver.rs`) dispatches on the variant
to `src/adapters/auth/secret.rs` (`op item get`, or `op read` for a section or an attribute) or `src/adapters/aws/
secret_store.rs` (`GetSecretValue`, `GetParameter`), and holds each secret it
read for the process whichever backend answered, so `#username` and
`#password` of one managed secret are one `GetSecretValue` and two fields of
one 1Password item are one `op item get` -- one biometric prompt. AWS credentials come through `AssumedRoles`
(`src/shell/aws_profile_credentials.rs`), the shared cache in front of the
`kurama env` AssumeRole path, so a tunnel, an IAM token and every reference
naming one profile assume its role once. A failure stays the one
`SecretError` the whole way -- a token request that needed the value ends with
it -- and its typed `SecretFailure` is what picks `SECRET_UNAVAILABLE` /
`SECRET_INVALID` / `SECRET_REJECTED` / `SECRET_FAILED`. Getting the credentials is not one of
them: `SecretError::unclassified` keeps the AssumeRole chain, so a wrong TOTP
stays `STS_*` and exit 4 instead of becoming a reference that is malformed.
The value comes back as a `Secret` (`src/domain/types/secret.rs`), which
redacts `Debug` and `Display`, zeroizes on drop and is read through
`expose()` only where a request, an export script or stdout takes it.
The files: `cargo xtask map secrets`.

## A key a person pastes

`keychain://<name>` is read by the same resolver from
`src/adapters/pasted_keys.rs`: the credential store of the run under the service
`kurama-secret`, where that store lasts (`Store::is_lasting`). Only the `token` and
the `client_secret` of the `[auth.<name>]` itself take it
(`SecretRef::deserialize_or_pasted`, `check_owner`), because `kurama login <name>`
is what puts a key there.

There is one way to ask for a key, one place that proves it and one that stores
it, and the command line and the home screen share them:

- `domain/functions/pasted_key.rs` tells a key from a reference and refuses a
  hidden character without showing the text.
- `shell/key_prompt.rs` asks at the terminal. The caller holds `HiddenInput` from
  before the question until the answer was tried: the echo is off, and what is
  typed meanwhile is thrown away, before the next question and when the guard
  drops, which Ctrl-C and a signal do too (`docs/development/flows/cli.md`).
  `shell/typed_input.rs` reads the bytes, past the buffer of `Stdin`, as it does
  for an MFA code. Only Enter gives an answer: Ctrl-D, and an input that ends or
  fails, give none, however much was typed. The terminal is asked to mark a paste,
  so one of several lines is one answer that is refused; from a terminal that
  marks none, each read is taken whole. It asks nobody in an agent's run,
  without a terminal, or while a screen is open. The dialog of the home screen
  holds what is typed in its model (`LineInput` wipes its memory) and draws dots.
- `shell/key_proof.rs` sends the preset's example with the key (`Trial`), which
  `ConfiguredSecrets::holding` answers with for that one source. A 401 or
  Slack's `"ok": false` is a refusal, and a 403 is none: the provider knows the
  key. Every other failure is an error that keeps nothing and names the command
  that tries again (`KeyNotTried`). An OAuth client secret and an example that is
  no plain GET are not tried, and no text says that they work.
- `key_proof::keep_key` stores the key and then writes config.toml under the lock of
  the file, and puts back what was in the store when the write fails.

Where a key is kept already, Enter alone takes it. One that cannot be read is an
error before the question, in a setup and in the dialog: only `kurama login <name>
--force`, which is there for that, and `kurama logout <name>` touch it. A new client
secret is held as a `Trial` holds a key, and `kurama login` keeps it once the grant
with it worked.

A kept key is not bound to a host: config.toml says where it is sent, as with an
`op://` reference, and `kurama login` names the hosts, or the issuer that names them,
before it asks (`name_recipients`); `Config::problems` refuses a section name that
could change what that line shows. When a
provider refuses it, `RefusedKey` in the error (`ApiRuntime::refused_key`,
`OAuthError::PastedSecretRejected`) becomes the hint `kurama login <name> --force`.
`kurama logout <name>` reads the stores and not config.toml, which may name the key
or the source of a token no more; `config_edit.rs` says so when an edit takes the
last reference away.

`PastedKeyError` (`src/ports/pasted_key.rs`) says why a key is not at hand, each
with what to do, and is `SECRET_UNAVAILABLE` (exit 3) on every path.

| Claim | Held by |
| --- | --- |
| A key is tried at the provider's host before it is kept or config.toml is written | `secrets_a_refused_key_is_not_kept` |
| Without an answer of the provider nothing is kept | `secrets_a_key_that_could_not_be_tried_is_not_kept` |
| The dialog's key is in no effect and no `Debug` | `a_pasted_key_is_tried_before_the_save_and_leaves_the_model_with_neither` |
| What is typed while a key is tried is neither shown nor left for the shell | `secrets_a_second_paste_is_neither_shown_nor_used` |
| Ctrl-C at the question leads back to the home screen, which gets the next key | `tui_ctrl_c_gives_up_a_key_and_keeps_the_list` |
| Only Enter gives an answer, and a paste of several lines is one | `secrets_only_enter_gives_a_key` |
| The echo comes back when the store hangs | `secrets_a_store_that_hangs_leaves_the_terminal_with_its_echo` |
| A setup that fails leaves the key that was there | `secrets_a_setup_that_fails_leaves_the_key_that_was_there` |
| A setup does not touch a key that cannot be read | `secrets_a_key_that_cannot_be_read_is_not_replaced` |
| A client secret is kept once its grant worked | `secrets_a_new_client_secret_is_kept_once_its_grant_worked` |
| An agent's run is not asked for a key | `secrets_an_agents_run_cannot_paste_a_key` |
| An agent's run does not remove a pasted key | `secrets_an_agents_run_does_not_remove_a_pasted_key` |
| An agent's run opens no dialog of the keychain, in a terminal either | `secrets_an_agents_run_opens_no_keychain_dialog_in_a_terminal` |
| A key is removed by its name without a section | `secrets_a_key_without_a_section_is_removed_by_its_name` |
| `logout --all` leaves a pasted key | `secrets_a_pasted_key_is_kept_in_the_keychain` |

## 1Password

Every `op` call goes through `src/adapters/auth/op_cli.rs`: it passes a
1Password service account token (the environment wins, else the keychain
entry named by `[onepassword] service_account_keychain`, read for `$USER`)
and, when no terminal is attached, kills the CLI after
`[onepassword] timeout` seconds, so an unanswered biometric prompt is
`SECRET_UNAVAILABLE` (exit 3) instead of a hang.
