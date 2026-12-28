# Work on several issues at once

How issues are declared, taken and run side by side.

Every session works in a worktree of its own, and the main checkout stays on
`main`. Several agents share this clone: a branch switched in a checkout they
share moves every one of them, and a pull there fast-forwards a branch another
session is on. A worktree once held 44 GB and the disk ran out (#86); since
the gates link the prebuilt DuckDB library and `add` clones the main
checkout's `target/`, one comes to about 4 GB after its first gate. One piece
of work, one worktree, one branch, one agent. Nothing here is a lock, and there is no board: every agent acts as the
same GitHub account, so the pull request is what says who is on an issue.

1. Pick the issue from `gh issue list --label ready`: one labelled `ready` is
   specified, unblocked and small enough for one pull request. A parent
   labelled `tracker` is done through its sub-issues, one labelled
   `needs-human` is a person's, and one with an open `blocked_by` waits.
   `cargo xtask conflicts <ISSUE>...` says which issues can run at the same
   time.
2. `cargo xtask worktree add <ISSUE> [SLUG]` makes the session's checkout:
   a branch `feat/<ISSUE>-<slug>` from `main` as just fetched, its `target/`
   cloned from the main checkout's, and the daily configuration copied into
   it. Work without an issue (dependencies, docs, CI) names its branch
   instead: `cargo xtask worktree add ci/split-branch-gate`.
3. Work in that worktree only. Never touch another branch's files from it.
   The base is `main` as `origin` has it.
   To run the branch against real services, use the `KURAMA_CONFIG_PATH` and
   the `kurama-<NAME>` that `add` printed, never the daily `kurama` and its
   config: a key one branch adds makes every other binary refuse the file.
4. Append at the end of the files nobody can split: `error_code.rs`'s
   `classify`, `args.rs`'s clap definition, `dispatch.rs`, `client.rs`'s
   `ClientKind`, `xtask/src/main.rs`'s subcommand branch and its HELP, and the
   table of commands.md. A conflict there is then one obvious hunk.
5. Do not refactor a hub file while others are running. A refactor goes on its
   own, checked by the report diff of `cargo xtask verify all`.
6. The gate on a branch is `cargo xtask branch-check`, in the pre-push hook. The
   checks of the pull request run the tests and every scenario on runners of their
   own, so branches do not wait for each other there. `cargo xtask check` is the
   integration-side one: in CI after every merge, on Ubuntu, and before a
   release.
7. Turn a review finding into a rule in `tests/architecture/` (with an id in
   its `rules.toml` and its `main.rs` list) or a check in xtask before
   closing it; `docs/development/prevention-layers.md` lists the layers
   that already exist. Only what could not be made a rule stays a matter
   of human review.
8. An issue is written with an `Affects:` line, a `## Scenarios` section when it
   changes what a user sees, and `blocked_by` links for what has to land
   first. A parent issue is labelled `tracker`, and one only a person can
   close is labelled `needs-human`. `Boundary: yes` on the line after
   `Affects:` says the change touches authentication, authorization, the
   handling of a credential or what an MCP client can reach: its pull request
   waits for the maintainer to read it, labelled `needs-human`, instead of
   merging once the checks pass.
9. `cargo xtask worktree remove <ISSUE|BRANCH>` deletes a worktree and its
   `target/`, and its branch once `origin/main` has merged it; run it after
   the pull request is merged. It refuses while the worktree holds work no
   remote and no other branch has.
10. Where an issue leaves a choice to a person, the agent picks the
    recommended option, implements it, and lists it under "Decisions" in its
    final report; the person approves them together. The agent stops to ask
    only before what cannot be undone, what bills an account, or what makes
    something public.

## Registries, `Affects:` and `## Scenarios`

The registries above are split so two branches touch different files.
Adding a feature adds a file; adding a scenario appends to one feature's
file. What is still shared is the `mod` list of `tests/scenarios/main.rs`
and the section list in `agent.rs`. `.gitattributes` gives the first,
a pure list, `merge=union`; the section list is code and is merged by hand.
The split separates two branches only while they are in two features: two
issues in one feature append to the same `.agent/features/<feature>.toml`,
which is why that file is `merge=union` too. The table of
commands.md is the other thing every branch appends to, and the one place a pair
`conflicts` calls parallel can still need a hand: append at the end.

`Affects: <feature>, <feature>` on one line of an issue body: the features
whose files that issue edits, named as in `.agent/features/`.
`cargo xtask conflicts <ISSUE>...` reads it through `gh` and answers, for
every pair, whether the two can be implemented at the same time.
`<feature>/<path>` narrows a declaration to one path, which that feature has
to claim; a directory entry is enough, so a file the issue is about to write
counts before it exists. Two issues that meet only in a file nobody can
split (the clap definition, the dispatch table, `ClientKind`, the error
classification, the xtask subcommand branch) are told to append at the end
rather than to take turns. A directory entry does not own a file another
feature claims by name, so `tests/fakes/` does not make the harness wait for
whoever edits `tests/fakes/session-manager-plugin`. Adding an
entry to a registry that is already split per feature
(`.agent/features/`, `tests/scenarios/`, `docs/agents/kurama/`) is not
declared: appending
there is what the split made safe. An issue with no `Affects:` line, or one
naming a feature the map does not hold, is an error and not a verdict:
"nothing in common" and "nothing was declared" never read the same.
The line holds names and commas only: a note written on it is reported
as a line that cannot be read, so the note goes on the next line.

`## Scenarios` in an issue body: the runtime scenarios that issue is done by,
one `- [ ] <feature>_<behavior>` checklist item each, so the first test to
write is read off the issue. The prose acceptance criteria stay; only what
runtime verification shows moves into the section. No command reads it: the
stocktaking on #86 found no defect the former `scenarios-check` caught.
