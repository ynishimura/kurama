# Install

[Guide](README.md) · [日本語](install.ja.md)

Each release publishes prebuilt binaries for macOS (Apple silicon and
Intel) and Linux (x86_64 and arm64):

```bash
brew install ynishimura/tap/kurama
# or, without Homebrew, into ~/.cargo/bin:
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/ynishimura/kurama/releases/latest/download/kurama-installer.sh | sh
```

To build from source, you need the Rust toolchain from
[rustup](https://rustup.rs) (1.95.0 or newer) and `~/.cargo/bin` on `PATH`:

```bash
git clone https://github.com/ynishimura/kurama.git
cd kurama
cargo xtask install-signed        # -> ~/.cargo/bin/kurama
```

`install-signed` builds the binary, signs it with a stable local identity and
installs it. It then asks once for your login keychain password, so that this
build can read the keychain entries kurama uses. After that, a rebuild does
not bring the dialog back. `docs/development/setup.md` covers the one-time
certificate setup. `cargo install --locked --path . --features bundled-duckdb`
also works, but it replaces the signature, so the keychain asks again.

For development, a default `cargo build` links a pinned official DuckDB
library, which `mise run setup` downloads and verifies, instead of compiling
DuckDB; `--features bundled-duckdb` compiles it, as releases do.
`--no-default-features` leaves out DuckDB and the httpfs download and keeps
AWS, API, database, S3 and terminal workflows. See
[development builds](../development/setup.md#development-builds).

In Bash, add `eval "$(kurama init bash)"` to `~/.bashrc`. This enables
`kurama env`, `kurama unset` and offline completion of simple words.
Use `kurama init bash --completion-only` to print just the completer.

For zsh, add one line to `~/.zshrc`, after `compinit`:

```zsh
eval "$(kurama init zsh)"
```

This defines a `kurama` shell function, so exported credentials land in the
current shell, and registers tab completion. Open a new shell and check:

```bash
kurama --version
whence -w kurama   # kurama: function
```

Tab completion covers:

- credential source names for `env`, `exec`, `login`, `logout` and `status`
- AWS profile names for `console` and auth source names for `token`
- API names and operation IDs for `api`, database names for `db`
  and workspaces for `data`
- files, where a command takes one: `kurama api ./op`, `kurama db app`,
  `kurama data ./sales`. Where a configured name begins with the word, that name
  is offered instead; `./` leads to the files

Each candidate comes with a description. For an operation, `-P` offers
`name=` with no trailing space, required parameters first, and skips names
already given. After `=`, it completes enum values, booleans, defaults and
examples from the description.

`--jq` completes response fields from the API's `openapi` description,
including paths such as `.content[].name` and quoted expressions such as
`'.content[] | select(.na'`. The word stays open, so you can keep typing an
unfinished quoted expression. For a plain path, the response is the one for
the `-X` method, or for POST when `-d` is given and GET otherwise. With
`--include`, fields are placed under `.body`. This needs `openapi` on the API
profile. An empty schema, or one that is only a dictionary, has no
candidates. Response schemas are followed to depth 6, and only the first
`oneOf` / `anyOf` branch is used. Candidates follow the schema even when the
actual response differs, and transformed output such as `map({a: .x}) | .[0].`
is not inferred.

Completion reads the configuration and local or cached OpenAPI files, so a
description at a URL that has not been cached yet has no operation
candidates. Completion never authenticates, fetches a description, or changes
the cache.

The completer calls the binary that printed the script by its absolute path,
bypassing the shell wrapper. Re-run the `eval` line when you switch binaries.
`kurama init zsh --completion-only` prints only the completion script, for setups that
manage `fpath` themselves.

## Make your first switch

```bash
kurama status                # See the profiles of ~/.aws/config and ~/.aws/credentials
kurama env dev               # Export temporary credentials into this shell
kurama unset                 # Clear the credentials when you are done
```

No profile yet, or prefer a picker? Run `kurama` in a terminal: Enter on `aws`
[connects it](tui.md) from the start URL of your company's IAM Identity
Center. In scripts and agents, start with `kurama exec dev -- <command>`.

<p align="center">
  <img src="../assets/kurama-first-run.webp" alt="kurama with nothing configured: a list of AWS and the providers to connect, aws selected, what it asks for and what it gives on the right" width="100%">
</p>

For an API, call it. Nothing has to be configured first:

```bash
kurama api github /user
```

The first time, kurama shows the page where the token is made and asks for it. The
token is not shown while you paste it. kurama tries it with one read, keeps it in the
login keychain, writes only its name into config.toml, and then answers your call.
`elevenlabs`, `openai`, `slack`, `contentful` and `fireworks` work the same way, and so
do `kurama exec`, `env`, `token` and `login`. `linear` does too, but its key is kept
before anything tried it: your call is the first to send it. A provider that needs more
than a key, such as `jira`, ends with the command that takes the rest. Without a person
at the terminal nothing is asked, and the error names the command to run.

`kurama preset setup github` does the same up front, adds kurama's Skill for Claude
Code, and says what to run next wherever it stops. It also takes a token that
1Password or AWS has already, as its [reference](configuration.md#secret-references):
`--set secret=op://Agent/kurama-github/credential`.

Then `kurama agent recipes` prints the recipes an agent can follow, such as finding
why an AWS Lambda function fails from its logs and the repository's recent
changes, read only.

## Requirements

kurama targets macOS and zsh (the default macOS shell). The MFA session cache,
the OAuth tokens and the API keys you paste live in the login keychain.

kurama also builds and runs on Linux (`x86_64` and `aarch64`, glibc). There it
gets a new MFA session or OAuth token on every run, until
`KURAMA_SESSION_STORE` names a place to keep them:

- `export KURAMA_SESSION_STORE=kernel`: the memory of the Linux kernel, in the
  persistent keyring of your user. It needs no desktop and no package, and
  serves SSH sessions and agents. Every program of the same user can read what
  is in it. An MFA session and a token end when they expire. A token that came
  with a refresh token stays until `kurama logout`. All of them end at a reboot,
  or when kurama did not run for three days. Docker's default seccomp profile
  refuses this keyring. A container that is allowed to use it shares it with
  the same user id on the host and in other containers.
- `export KURAMA_SESSION_STORE=secret-service`:
  the keyring of a desktop you trust. Install `libsecret-tools` and GNU
  coreutils and unlock the default Secret Service collection. Other
  applications with access to that collection may read the entries. SSH, agents
  and commands without terminal input skip it. A key you paste is kept only
  here on Linux, so those runs need a [reference](configuration.md#secret-references) to
  1Password or AWS instead.

Set it in your shell profile, so that `kurama logout` finds what `kurama login`
kept: unsetting it deletes nothing. macOS ignores the variable.

Where nothing is kept, no plaintext cache is created. `kurama login` then still
checks that the login works and exits 0; it says that the session or token lasts
for that command only, why, and what to do. A store you asked for that fails
(locked, not installed, refused by the kernel, full, or a token over its limit
of 8192 bytes on a desktop and 32767 in the kernel) ends `kurama login` with
exit code 3 instead. `kurama status` shows `not kept` with the same reason.
Supply the 1Password service account token via `OP_SERVICE_ACCOUNT_TOKEN`.

The [Linux smoke test](../../.github/workflows/linux-smoke.yml)
checks the latest stable release on both architectures after the release workflow
and on manual dispatch. To repeat it on Linux with Bash, jq, coreutils and zsh,
run `bash .github/scripts/linux-smoke.sh /path/to/kurama` from a checkout.
It checks offline SQL, agent JSON, headless startup and zsh registration.
For experimental Alpine Linux source builds on x86_64 and aarch64, see
[dynamic musl builds](../development/setup.md#alpine-linux). No musl
binary is published. Windows is unsupported.

What you need depends on what you connect. An API key needs neither 1Password nor
AWS: kurama asks for it and keeps it.

- For AWS: the start URL of your company's IAM Identity Center, from which the
  [home screen](tui.md) signs in and makes the profiles. Or what
  `~/.aws/config` has already: role profiles, with access to their source credentials,
  SSO profiles, or IAM user profiles (no `role_arn`) whose own keys are the credentials
- Optional: the [1Password CLI](https://developer.1password.com/docs/cli/) (`op`)
  for `op://` secrets, and to fill in MFA codes; the item is set up in
  [Configuration](configuration.md). Without an item, kurama
  [asks for the code](aws.md#mfa-session-cache) on the terminal

## Updating

```bash
brew upgrade kurama                          # a Homebrew install
cd kurama && git pull && cargo xtask install-signed   # a build from source
```

To update a shell-installer install, run the installer again. Then open a new
shell (or re-run the `eval` line) so the wrapper and completions come from
the new binary. A new binary may ask for keychain access once per entry; see
[Keychain prompts](aws.md#keychain-prompts-and-unattended-use).

Grant that first access from a terminal. macOS grants keychain access per
binary signature, and without a terminal there is no prompt to approve. In
that case the read fails with
`macOS denied this build access to the keychain entry`, and `env` / `exec` get a
fresh MFA session instead of reusing the cached one. `kurama status` shows the
session as `stored, macOS asks`, in a terminal too: a list asks for nothing. A key you pasted cannot be fetched
again, so a run that needs it stops with exit code 3. One approval in a terminal
fixes this; `kurama login <source>` asks for it.

## Uninstalling

```bash
kurama logout --all      # remove the MFA sessions and OAuth tokens of what is configured; it names the keys you pasted
kurama logout <source>   # remove a key you pasted, once for each
brew uninstall kurama    # or: cargo uninstall kurama, or rm ~/.cargo/bin/kurama
```

Log out before you remove the binary: nothing else removes what is in the
keychain. `logout --all` takes the MFA devices from `~/.aws/config` and the sources
from config.toml. What is left of a source
whose section is gone goes with `kurama logout <source>` too; Keychain Access has
the pasted keys under the service `kurama-secret` and the tokens under
`kurama-token`.

Then remove the `eval "$(kurama init zsh)"` line from `~/.zshrc`. Your
configuration stays in `~/.config/kurama/`.
