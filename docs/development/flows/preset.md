# Presets

How a preset is listed, expanded against config.toml and saved.

Presets: `kurama preset` (`src/shell/cli/commands/preset.rs`) lists the
catalog, const data in `src/domain/types/preset.rs`, without reading
configuration. `preset setup` (`commands/preset_setup.rs`) is the one verb
that uses a preset. Its `configure` step expands it through
`domain/functions/preset_render.rs`: `plan_preset` decides the names
(`--as` renames the `[api.*]` only), whether an existing `[auth.*]` is
reused (its contract must be the preset's; references are compared as
written, never resolved), the scopes that auth gets, the missing inputs, the
setup steps and the TOML. `domain/functions/preset_inputs.rs` checks the inputs
first: a secret is a whole reference, and what goes into a URL is a host name, so
that the credential is sent to no other host. A secret that was not given is asked
of the person at the terminal in `commands/preset_configure.rs`: the sections are
planned with `keychain://<auth>`, the key is tried with them, and only then is it
kept and the file written (`docs/development/flows/secrets.md`). The read that
proved it is the `first_read`. `plan_against_file` and
`check_plan` run the plan against config.toml through the config writer: the
scopes, if any, with `Edit::extend`, then the TOML with
`append_to` and `validate`, and `ConfigFile::save`
writes what passed -- except on `--dry-run`, which reports the TOML and
stops. An `[api.*]` the file already has is kept, so a rerun resumes. The
later steps reuse other features rather than copy them: `check` types the
`[api.*]`, `credential` reads the API's row of `agent_ready::readiness_rows`,
`agent` writes kurama's Skill through `agent_install::place`, and
`first_read` sends the preset's example through `ApiRuntime::call` after
`check_api_request` (the `[agent]` policy), noted in the audit entry
`cli/mod.rs` opens for it. The first failed step's error is returned as it
is, so `ErrorCode::classify` gives it the code it has everywhere. A preset is
never read at runtime: what it writes is ordinary configuration.
A command that finds no section of a preset's name runs the `configure` step first
(`commands/connect_first.rs`) and goes on with the file as it is then: `api` from
`commands/api.rs`, and `token`, `login`, `env` and `exec` from
`resolve_or_connect` of `commands/source.rs`. Only a person at the terminal is asked
(`can_ask_a_person`), only where the command goes to the API or needs the credential,
and only where the plan adds an `[auth.*]` of its own (`AuthAction::Add`): one that is
there is neither changed, which could end a login that works, nor used for a host its
writer did not name. `api` checks its arguments against the planned sections before the
question (`check_arguments`). Everybody else gets the error of the unknown name with
`NotConnected` in its chain, which `ErrorCode::hint_of` turns into the plan's command.
The home screen runs the `configure` step without the options, with the same
`plan_against_file`, `check_plan`, `key_proof` and `ConfigFile::save`; see
`docs/development/flows/tui.md`. `PresetPlan::at_provider` and `store` are the
setup steps it shows beside its questions.
Files: `cargo xtask map preset`.
