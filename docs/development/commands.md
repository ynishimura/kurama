# xtask commands

Every `cargo xtask` command; `cargo xtask --help` is the short form. The xtask test `the_commands_table_the_help_and_the_dispatch_name_the_same_commands` holds this table to the help and the dispatch.

| Command | Purpose |
| --- | --- |
| `cargo xtask doctor` | Toolchain, the feature map's test filters and the fakes are ready, which optional tools are installed, and (a warning) which sections of `README.ja.md` and `docs/guide/*.ja.md` are behind the English. The feature map's paths are held by ARCH-003 and its scenario names by `verify`'s coverage gate |
| `cargo xtask map [FEATURE ...]` | Feature map: entry file, files with their `//!` purpose line, test filters, the features its code imports and those whose code imports it, runtime scenarios |
| `cargo xtask search <PATTERN>` | Public symbols whose name contains PATTERN, with file:line and doc |
| `cargo xtask impact [--base REF]` | Changed files -> features and the features that depend on them -> test filters -> scenarios (JSON) |
| `cargo xtask conflicts <ISSUE>...` | Before starting: whether those issues can be implemented at the same time, from the `Affects:` line each issue body declares (`--json`) |
| `cargo test --features test-fakes -- <filters>` | Unit and integration tests for one feature (`tests` from `map`), linking the pinned DuckDB library as the gates do |
| `cargo xtask verify <all\|affected\|FEATURE\|PREFIX>` | Run runtime scenarios, write `target/agent/verification-report.{md,json}`; a run that reports fewer scenarios than it asked for fails on the `coverage` gate |
| `cargo xtask tui-check [--update-snapshots]` | After a TUI change: the static checks, render snapshots + UI contract, PTY scenarios; writes `target/agent/tui-report.md` with every captured screen |
| `cargo xtask mutate [PATH ...]` | Mutation testing (cargo-mutants) of the lines the branch changed under `src/` and `xtask/src/`, each kurama mutant running the unit tests and scenarios of the features that own its file and the scenarios of those that own a file it imports, or of whole files with PATH (the run prints both counts first): a mutant that survives names a test that passes for the wrong reason; it prints the mutant count and an estimate before it starts, and times a mutant out at twice the unmutated tests; writes `target/agent/mutation-report.md`. It replaces function bodies and negates conditions, and writes none of the shapes `cargo xtask mutate --help` lists, so a green run is not a claim about those. No gate runs it; the `mutants` label on a pull request runs it in CI (`mutants.yml`) |
| `cargo xtask db-up` / `db-down` | Start (or remove) the PostgreSQL 17/18 and MySQL 8.4 that `KURAMA_TEST_DB=1 cargo test --features test-fakes --test real_db` reads; needs Docker, and the gate never runs it |
| `cargo xtask check` | The CI gate: the static checks, every test, with DuckDB compiled from source as it ships; writes the report; then caps `target/` at 12GB |
| `cargo xtask sweep` | Bring `target/` under 12GB: the incremental caches first, the oldest artifacts only if that is not enough (`target/agent` stays). `mise run sweep` runs this |
| `cargo xtask install-signed` | Build, code sign with a stable identity and install `~/.cargo/bin/kurama`, add its `cdhash` to the partition list of every keychain entry kurama reads (asking for the login keychain password once), so no build asks again; `--as NAME` installs the same signed build as `~/.cargo/bin/NAME` and leaves `kurama` alone |
| `cargo xtask branch-check` | The branch-side gate: the static checks, the architecture rules and the tests of the affected features. `pre-push` runs it from a feature branch (and `check` from `main`). The cases and scenarios are left to the checks of the pull request (`pr.yml`), which run every one, on Ubuntu; `verify affected` runs those of the branch here. Stale real-environment evidence only warns (`real-verification WARN`). At most `KURAMA_XTASK_GATE_SLOTS` (default 2) run at once across the clone's worktrees, static checks included; another waits for a slot and names the processes and worktrees holding them |
| `cargo xtask worktree add <ISSUE> [SLUG] [--install]` or `add <BRANCH> [--install]` / `list` / `remove <ISSUE\|BRANCH>` | A session's checkout, `../<repo>-<NAME>`: a branch from `origin/main` as just fetched (the local `main` without `origin`), `feat/<ISSUE>-<slug>` for an issue or the `BRANCH` given for work without one (NAME is the branch with `-` for `/`), its `target/` cloned from the main checkout's (`cp -c`, less `target/agent/`), the daily configuration copied to `.kurama/config.toml`, and with `--install` a signed `kurama-<NAME>`. `list` prints every worktree's `target/` size and the sum; `remove` deletes the worktree, its `target/` and `kurama-<NAME>`, refused while it holds uncommitted changes or commits no remote and no other branch has, and the branch too once `origin/main` has merged it. Every session works in one, so the main checkout stays on `main` |
| `cargo xtask issue-check <FILE\|-\|ISSUE>` | Before posting: whether an issue body's `Affects:` line resolves; a file or stdin reads nothing from GitHub, and labels and `blocked_by` are not checked |
| `cargo xtask verify-real <FEATURE>` / `--check` | Run the real-environment probe a feature declares under `real` in `.agent/features/` (only when the variables it requires are set; `throwaway` access only for an allowlisted environment), or, for a feature whose `real` says `cases = "..."`, its `[real]` cases through `verify --layer real <FEATURE>`, and write `.agent/real/<FEATURE>.json`, to commit with the change; `--check` holds that evidence to the current files, fixtures and a credential scan without running anything. `branch-check` warns for a changed feature with a probe and no fresh verified evidence; a `pending` feature is named as unverified. `database` is probed through `cargo xtask db-up` |
| (every checking command) | `check`, `branch-check`, `verify`, `tui-check` and `mutate` first run the static checks -- `cargo fmt --check`, `cargo clippy -D warnings` over every target with `test-fakes`, the library compiled with `--cfg dead_code_audit`, `cargo machete` when installed -- and stop at the first failure, before any test is built; `COMMANDS` in `xtask/src/main.rs` decides which commands do. They and every test build after them link the pinned DuckDB library `scripts/dev-analytics.sh` verifies, as a default build does, except in `check`, which builds what ships (`--features bundled-duckdb`) |
| `cargo xtask verify --layer local [all\|FEATURE]` | The local layer: `db-up`, the cases under `tests/cases/` that declare `[local]` run against those databases with `KURAMA_CASE_LAYER=local` (the same generated tests, the layer's own `config` / `args` / `expect`), then `db-down` whatever happened (databases that were already up are left up); reports with `"evidence": "local"` under `target/agent/scenarios-local/` and `verification-report-local.{md,json}`. Without Docker it runs nothing and writes `scenarios-local/not-run.txt` with the reason instead of failing |
| `cargo xtask verify --layer throwaway [all\|FEATURE] [--profile NAME] [--yes]` | The throwaway layer: the disposable AWS stacks the cases that declare `[throwaway]` name (`xtask/src/throwaway_stacks.rs`: `iam-api`, `bastion`, `rds-iam`, `dsql`, `s3-data`, each a `*-up.sh` / `*-down.sh` under `tests/api/`, `tests/db/` or `tests/s3/` with its cost and duration from the script header), created in `--profile` (default `kurama-sandbox`) through `kurama exec`, the cases run against their outputs with `KURAMA_CASE_LAYER=throwaway` and `"evidence": "throwaway"` under `target/agent/scenarios-throwaway/`, then every stack the run created deleted and its deletion checked with `describe-stacks`, whatever happened in between; each stack is named after the run (a stack AWS already knows is refused, never taken over), a `cleanup:<stack>` gate per stack says created-and-deleted or left, with the exact command that removes it, and `cleanup.sh` next to the reports lists every `down` with the run's names and configuration from before the first `up`, stays while a stack may be left, and stops the next run until it has been run. Without `--yes` it prints the stacks and the estimate, writes `scenarios-throwaway/not-run.txt` ("approval needed" and the command to run) and fails; a gate never passes `--yes`, because a stack bills the account |
| `cargo xtask verify --layer real [all\|FEATURE]` | The real layer: the cases that declare `[real]` run against the real services with `KURAMA_CASE_LAYER=real` -- no fake endpoint, the person's own PATH, `~/.aws` files and 1Password, the daily configuration (`KURAMA_CONFIG_PATH`, else a worktree's `.kurama/config.toml`, else `~/.config/kurama/config.toml`) as the base plus the layer's own sections, the sandbox HOME and file-backed stores so nothing reaches the keychain. Each case runs only when what it `requires` (`profile:`, `auth:` / `api:`, `keychain:`, `env:`) is there; the rest go to `scenarios-real/not-run.txt` by name with what to prepare, which `verify-real` records as the reason the case is unverified. The service account token comes from the keychain into the process environment and nowhere else; every report is scanned for a credential before `verify-real` may read it |
| `cargo xtask release <VERSION>` | On a clean `main`, the release commit on a new branch `chore/release-<VERSION>`: the `[package]` version in `Cargo.toml`, the workspace entries of `Cargo.lock` (`cargo update --workspace`), `## <VERSION> - <today>` under `## Unreleased` in `CHANGELOG.md`, and `site/commands.json` from the new build. Refuses, before it changes anything, when `Unreleased` is empty, the version is not later than the current one, or `verify-real --check` fails. Prints the push, the `gh pr create` and, for after the merge, the tag that starts `release.yml` |

The fake STS, federation, OAuth and API endpoints (wiremock), the fake `op`,
browser and `gh` (`tests/fakes/`; `xtask/tests/` runs `worktree` against the
fake `gh` and a scratch repository named by `KURAMA_XTASK_ROOT`), the sandbox HOME, the file-backed session cache
and token store (`--features test-fakes`) and the report writer all live
behind those commands. `cargo xtask --help` lists the xtask commands. `mutate`
needs `cargo-mutants` installed (`cargo install --locked cargo-mutants`), the
way the unused-dependency gate needs `cargo-machete`. Scope `mutate` with a
PATH: each mutant leaves a generation of artifacts in `target/`, and the
bundled DuckDB makes those generations gigabytes.

Run `mise trust` and `mise run setup` once per clone to install the pinned
Lefthook, cargo-machete and cargo-sweep tools and the `pre-push` hook, and to
build `xtask` itself: on a cold `target/` the first `cargo xtask map` spends
about two minutes compiling before it prints a thing, which is long enough
that the instruction above gets skipped. The hook
runs `cargo xtask branch-check` for a push from a feature branch and
`cargo xtask check` for one from `main`, then `mise run sweep`, and
stops a failing push. Two `check` runs queue on one lock in the clone's common
git directory instead of compiling at the same time.
`check` also caps `target/` at 12GB on its own: DuckDB is compiled from source
and Cargo keeps every generation. The cap drops the incremental caches first,
because the artifacts with the oldest modification time are the C++ crates
nothing changes, and evicting those made the next gate spend five minutes
rebuilding DuckDB. `cargo xtask sweep` is the same cap for a manual run.
Push from the
branch's own worktree after committing: the gate checks the current working
tree. On GitHub, `pr.yml` runs rustfmt, clippy and every test, case and scenario
on Ubuntu for every pull request, split across runners. The `main` ruleset
requires `rustfmt` and `clippy and unit tests`, which collects the results of all
of them. The full gate, `ci.yml`, runs on Ubuntu
after every merge, and on a chosen platform by `workflow_dispatch`, with optional
coverage. See `docs/development/setup.md`.
