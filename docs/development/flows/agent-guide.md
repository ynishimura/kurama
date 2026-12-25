# Agent guide

How `kurama agent` prints the guide in `docs/agents/kurama/`.

`kurama agent` prints `start.md`: the rules, an example of each task and the list of the
topics. It has to stay short, because a caller cuts a long page and guesses the rest: a
unit test keeps it under 150 lines. `kurama agent <TOPIC>` prints one chapter,
`docs/agents/kurama/<TOPIC>.md`, and `kurama agent all` every page.

The chapters are `TOPICS` in `src/shell/cli/commands/agent.rs` (`include_str!`, so they
always match the binary). To add one: the file, its line in `TOPICS` and its row in the
list of `start.md`; the tests name what is missing. A topic has aliases, such as `exec`
for `commands`: every command finds a chapter by its own name.

With `--json`, `data`, `db` and `s3` are the request contracts of those commands
(`*_contract.rs`), another topic is its text in a document, and no topic is the catalog of
every command (`agent_catalog.rs`). `--skill` prints `docs/agents/SKILL.md`, the Agent
Skill that tells an agent to read the guide first.
