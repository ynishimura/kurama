# Dynamic zsh completion

How completion reparses the argv prefix and generates candidates without authenticating or fetching.

Dynamic zsh completion: `main` runs `CompleteEnv` before runtime setup;
`shell/cli/completion.rs` reparses the completed argv prefix with clap and
uses `adapters/completion.rs` to read configuration, AWS profiles and local
or cached OpenAPI descriptions synchronously. Candidate generation is
pure in `domain/functions/completion_candidates.rs`. The printed zsh
function calls the generating binary's absolute path without the export
wrapper; `name=` candidates suppress the trailing space. An argument whose
`ValueHint` is a path offers the names it has (`[api.*]`, `[db.*]`, `[data.*]`); where none
begins with the word, the binary answers a tab and `files` or `directories`,
and the shell completes the path itself, with its own quoting and `~`
(`leave_paths_to_the_shell`). Completion never
authenticates, fetches or writes files. The harness marks direct and real-zsh
completion sessions automatically and applies shared zero-call/file checks.
Only direct runs expose child exit codes; the completing child's stderr
goes to `KURAMA_COMPLETION_STDERR` when set and to `/dev/null` otherwise,
so a person pressing Tab sees nothing while every scenario fails on a
diagnostic. Real-zsh PTY also checks visible diagnostics and command
insertion.
Files: `cargo xtask map shell-integration`.

## Bash

`kurama init bash` uses the same offline candidate engine through clap's
Bash adapter. It reads delimited results into an array, accepting simple
words only. The completer invokes the binary directly. Only the wrapper
uses a temporary export script, and it sources that script on success.
Paths are Bash's own completion, switched on with `compopt`. Bash 3.2 has none:
there it is on for every word without a candidate.
