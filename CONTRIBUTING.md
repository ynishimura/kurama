# Contributing to kurama

Thank you for taking the time. kurama handles credentials, so the bar for a
change is that it is shown to work by the binary itself, not only by unit
tests. This page is the path from a clone to a pull request.

## Before you start

- **Platform.** kurama targets macOS and zsh, and that is where the gate is
  run. Linux (glibc, x86_64 and aarch64) is a supported build target without
  the keychain-backed caches (MFA sessions, OAuth tokens, the 1Password
  service account entry). The full gate runs on Ubuntu too, after
  every merge (see the [record](docs/development/setup.md#full-gate-record)). Windows and musl are not supported.
- **Talk first for anything large.** Open an issue with the template before a
  change that adds a command, a configuration key or a dependency.
- **Security issues** do not go in a public issue: see [SECURITY.md](SECURITY.md).

## Setup

You need:

- [rustup](https://rustup.rs) with Rust 1.95.0 or newer, and the `rustfmt`
  and `clippy` components;
- [mise](https://mise.jdx.dev);
- a C and C++ compiler (the Xcode Command Line Tools on macOS, `gcc` and `g++`
  on Linux), for kurama's DuckDB type bridge and, in the build that ships,
  DuckDB itself;
- `git`, `curl` and network access for the first build, which downloads
  DuckDB's `httpfs` extension and checks its SHA-256 (set
  `KURAMA_HTTPFS_ARCHIVE` to a downloaded archive to build offline);
- `zsh`, for the scenarios of the zsh integration (`cargo xtask doctor` says when
  it is missing).

Then, once per clone:

```bash
mise trust
mise run setup          # pinned Lefthook, cargo-machete, cargo-sweep; the pre-push hook; the DuckDB library
cargo xtask doctor      # toolchain, metadata and the fake environment are ready
```

The first `cargo xtask` compiles for a couple of minutes. A default build
(`cargo build`, `cargo test`, rust-analyzer, the `cargo xtask` gates) links a
pinned official DuckDB library, which `mise run setup` downloads once and
verifies; `scripts/dev-analytics.sh env` fetches it again after a DuckDB
upgrade or `cargo clean`. What ships compiles DuckDB from source
(`--features bundled-duckdb`: `cargo xtask check`, `cargo xtask
install-signed`, releases), which takes longer. Nothing here needs AWS,
1Password or a real keychain: the tests run the real binary against fake STS,
OAuth, API and 1Password endpoints (`--features test-fakes`).

## Making a change

[AGENTS.md](AGENTS.md) is the working agreement, for people and coding
agents alike; the details it links live under `docs/development/`. The short
version:

1. **Find the feature.** `cargo xtask map <feature>` lists its files, tests
   and runtime scenarios. Read those, not the whole tree.
2. **Search before adding.** `cargo xtask search <word>` lists the public
   symbols that already exist.
3. **Write the failing test first.** A unit test next to the code, and a
   runtime scenario (`tests/cases/<feature>/<id>.toml`, or
   `tests/scenarios/<feature>.rs` for what data cannot say) whenever
   user-visible behavior changes. `cargo test --features test-fakes --test
   cases <id>` runs a case file as soon as it is saved.
4. **Implement,** then run
   `cargo test --features test-fakes -- <filters>` and
   `cargo xtask verify affected`.
5. **Update the feature map** in `.agent/features/` when you add files or
   scenarios; `cargo xtask doctor` and the architecture tests name what is
   missing.
6. **Record user-visible changes** under `Unreleased` in
   [CHANGELOG.md](CHANGELOG.md). The `CHANGELOG entry` check fails a pull
   request that changes a command, an option or a configuration key without
   one; the label `no-changelog` skips it when no user sees the change.

A plain branch is enough to contribute from a checkout of your own; agents,
and anyone working on several things at once, use `cargo xtask worktree add`,
since a branch switched in a shared checkout moves everyone in it. Neither do you need `cargo xtask install-signed` or its signing certificate
to contribute: that only keeps keychain grants across rebuilds of the binary
you use every day.

Every failure the binary reports is one `error[CODE]: message` line, an
optional `hint:` line and an exit code (1 tool, 2 usage, 3 human action,
4 remote rejection). A new failure kind gets a code, a hint when a person has
to act, and a scenario.

## The gate

`cargo xtask check` is the gate: formatting, `clippy -D warnings`, the
dead-code audit, every test and every runtime scenario. `cargo xtask
branch-check` is the part of it that your changes select: run that before you
open a pull request, and say in its description how it ended. No check on GitHub
runs the scenarios on macOS for a pull request.

The pre-push hook runs `cargo xtask branch-check --quick` on a feature
branch: the static checks, the architecture rules and the tests of the
features you changed. Without `--quick` it runs their scenarios too. Two things
may come up:

- **Real-environment evidence.** A feature that talks to a real service
  (AWS, 1Password, a database) keeps evidence of a run against that service
  in `.agent/real/`. If your change touches such a feature, `branch-check`
  warns at `real-verification`, because only an environment with those
  services can refresh the evidence. Say so in the pull request; a maintainer
  runs `cargo xtask verify-real <feature>` before a release.
- **Mutation testing** of the changed lines runs only when asked for: the
  `mutants` label on the pull request, or `cargo xtask mutate` locally. It
  can take hours on a large change, and blocks neither the push nor the
  merge.

In either case run `cargo xtask check` instead and push with
`LEFTHOOK=0 git push`.

What each layer of the gate catches, where it runs and how it was seen to
fail is in [docs/development/prevention-layers.md](docs/development/prevention-layers.md).

## CI

CI runs in two parts. Every pull request, forks included, and every push to
`main` runs `.github/workflows/pr.yml`: `cargo fmt --check`, clippy with
`-D warnings`, the unit tests (the library and xtask), the architecture rules
and a few scenarios on Ubuntu. The `main` ruleset requires `rustfmt` and
`clippy and unit tests`. The latter waits for every bundled DuckDB job to
succeed, including the Linux smoke test. Development builds run separately.
They are a subset of the local gate, not a replacement: the other scenarios and
the TUI checks run only there and in the full gate.

The full gate (`.github/workflows/ci.yml`) runs on Ubuntu after every merge, and
**never on a pull request by itself**. A maintainer dispatches it
(`workflow_dispatch`) before every release
([releasing.md](docs/development/releasing.md)), and before the merge of a pull
request whose author could not run the local gate on macOS.
A dispatch can only run a branch of this repository, so a pull request from a
fork is copied to a `ci/pr-<N>` branch first, once the maintainer has read
the diff (the workflow runs the pull request's code, `build.rs` included):

```bash
gh pr checkout <N> --branch ci/pr-<N>
git push origin ci/pr-<N>
gh workflow run ci.yml --ref ci/pr-<N> -f platform=all
gh run watch
git push origin --delete ci/pr-<N>
```

A pull request from a branch of this repository is dispatched on its own
branch the same way. The workflow holds no secrets and a read-only token, so
there is nothing for a pull request's code to take, and nothing it runs
reaches AWS, a real database or a real keychain: those checks
(`cargo xtask verify-real`, `verify --layer local|throwaway|real`,
`KURAMA_TEST_DB=1`) are run by a maintainer where that environment is.

## Pull requests

- Target `main`. It takes changes only through a pull request, merged with a
  merge commit: squash and rebase merges are off, so the branch's own commits
  stay in `main`'s history. A pull request needs a maintainer's approval, the
  PR checks, and a branch up to date with `main`.
- Keep one concern per pull request; a refactor goes on its own.
- Fill in the template: what changed, the impact from
  `cargo xtask impact`, the verification report, and what the fakes could not
  reach.
- By contributing you agree that your contribution is licensed under the
  [MIT License](LICENSE).
