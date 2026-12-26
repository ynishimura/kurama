# Feature map, scenarios and cases

What `.agent/features/`, `tests/scenarios/` and `tests/cases/` hold, and how the verification layers run a case.

`.agent/features/<feature>.toml`: hand-written feature map, one file per
feature holding a single table named after the file, validated by tests and
`cargo xtask doctor`. The `cargo test` filters are not hand-written: they are
derived from `files`, because a substring over test *names* cannot be checked
against a list of *paths*, and one that selects a single test of a file reads
exactly like one that selects them all. `tests` holds only the filters no
path can imply -- an integration-test binary under `tests/` names its tests
at the top level, and the harness's own (`support::`) are compiled into
`scenarios` -- and `doctor` fails a declared filter the paths already
cover, and a test no filter selects. xtask's own tests need none: `xtask/src/<module>.rs` is `<module>::`,
`main.rs` is `main_tests::`, and every test of `xtask/tests/<name>.rs` starts
with `<name>_`, which a test enforces; it declares only ARCH-039's test, which
fails when an xtask test `rules.toml` names is renamed. The features a feature depends on are not
written down: `map` and `impact` read them off the imports of its `src/`
files (`xtask/src/deps.rs`), leaving out those of the registration hubs
(`cli-entry`, `errors`), which import every feature to register it. `impact`
walks a changed `src/` file to every file that imports it, stopping at the
hubs, then takes one dependency step, because a scenario runs the code its
feature's code imports; a changed file outside `src/` follows the
dependencies transitively, and a file of `verification-harness` (the
harness, a scenario file, a case, a fake) selects every feature that has a
scenario, because every scenario runs on it. So a change to a leaf selects
its neighbours, and a change to shared code still selects every scenario
that goes through it. Code a feature reaches only through the dispatch
table is not seen: `mcp` runs `db` and `data` by starting the binary again,
so `database` and `local-analytics` name the two scenarios of `mcp` that query
through them; `check` runs all of `mcp`'s.

`tests/scenarios/<feature>.rs` + `tests/support/mod.rs`: runtime verification
against the real binary, one file per feature with `main.rs` holding only the
module list. The harness checks every scenario for a secret of the fakes on
disk, on stderr, on a terminal and on a stdout that is not made to print it
(`fake_secrets` and `is_printed_by`; a new fake that hands one out adds it to
the first, and one that a file holds by design to `FILED_SECRETS` with that
file), for a request that is on no list of its run, for a role whose
credentials a run asks for twice (a run of several commands states its
`sso_role_calls` instead), and for error logs in successful runs. Each scenario
writes `target/agent/scenarios/<name>.json`, with the `combination` the
scenario verifies (a TOML case declares one; a Rust scenario has none) and the
`evidence` it ran against (`fake`).

`tests/cases/<feature>/<id>.toml`: a scenario declared as data
(`tests/support/cases.rs`): what the user gives (`[input]`), how the fakes
answer (`[fakes]`), and what is expected (`[expect]`, one key per
`expect_*` of the harness), plus the `combination` it verifies.
`tests/cases.rs` (a libtest-mimic harness) finds the files when it runs and
makes each one a test named after it, so a case
lists, filters, reports and mutates like a Rust scenario, and adding or
editing one needs no generated file and no rebuild; the directory is
its feature, so the feature map never lists it. A check a case fails is
named by its key (`expect.exit_code: exit code is 4: observed exit code
Some(2)`). `[expect]` reads the last run and a `[[expect.runs]]` block
with `run = N` run `N` of a case with `then_run`, with the same keys;
what spans every run -- the secrets read, the files written, the env
script -- reads the same wherever it sits. A run that calls STS, `op`, the
authorization server, an API or its description, federation, IAM Identity
Center, a secret store, Obsidian or the browser fails where no block about
it has the key of that call; the failure names the key and the calls, and
`may_call = ["op_calls"]` leaves a kind open. That holds for `[local]` too. An `api_calls` that names no
`authorization` says the requests carry none, unless every request is
checked for it under `calls`, or a `signing_region` says it is a
signature (`tests/support/expect_detail.rs` holds the request-by-request,
any-order request-count, STS-call, description, error-line, table and
file-pattern checks). `[fakes] person` is what the person at the Mac answers, one word
for each question, and `asked` what the dialog said; without `person` nobody can be
asked. `{home}` in an argument, stdin, `home_files` or the
`aws_config` is the sandbox HOME, which the harness fills in once it exists. A
case says nothing a Rust scenario
could not: an expectation with no `expect_*` gets the method first. Rust
is for what data cannot say -- TUI/PTY, completion sessions, parallel and
interrupted runs, a seeded description cache, corrupt caches.
`[local]` is the same case against the databases
`db-up` starts (its own `config`, `combination` and `expect`);
`cargo xtask verify --layer local` runs it with `KURAMA_CASE_LAYER=local`
and its report says `"evidence": "local"` under `scenarios-local/`.
`[throwaway]` is the same case against AWS resources the run creates and
deletes: `stacks` names them (`iam-api`, `bastion`, `rds-iam`, the
templates under `tests/api/` and `tests/db/`), its `config` reads their
outputs through `{iam_api_url}`-style placeholders and the profile through
`{throwaway_profile}`; `cargo xtask verify --layer throwaway` runs it with
`KURAMA_CASE_LAYER=throwaway` against AWS itself (the person's `~/.aws`
files and the `[onepassword]` and `[aws]` tables of their configuration,
so `sts_proxy` carries the STS requests; no fake endpoint, the sandbox
HOME), and only after `--yes`.
`[real]` is the same case against the real service, with `requires` naming
what the person's environment has to hold; `cargo xtask verify --layer real`
runs it without the fakes on the daily configuration, and a
feature whose `real` says `cases` has those cases as its `verify-real`
probe. What only a person can run is declared in
`tests/cases/needs-human.toml` with what to prepare.

Every value `kurama inventory` enumerates is a coordinate
`dimension=value`: a command that is not hidden (`command=config-check`), a
value an option takes (`status.kind=db`), a value of an enum config key
(`source=oauth`, `grant=device_code`), a secret scheme (`secret=op`), a
client kind (`client=data`). Each one is named by some case's `combination`
(a layer's own `combination` counts), or declared with the reason in
`tests/cases/not-applicable.toml` or `tests/cases/needs-human.toml`; a
declaration names one coordinate, and a value the inventory enumerates when
its dimension is one the inventory has. ARCH-047
(`tests/architecture/cli.rs`) runs the built binary's `kurama inventory` and
names every coordinate that is neither, so a new command, option value or
enum value arrives with its case or with the reason it has none.
