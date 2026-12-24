## What changed

<!-- One paragraph. Link the issue. -->

## Impact

<!-- Paste `features`, `dependent_features` and `scenarios` from `cargo xtask impact`. -->

```json
```

## Verification

<!-- What you ran and what it showed: `cargo xtask branch-check` runs the
     scenarios your changes select and writes
     target/agent/verification-report.md. Say how it ended; do not paste the
     report. On Linux it leaves out the zsh scenarios: say so. -->

## Definition of done

- [ ] Existing implementation searched; no duplicate capability added
- [ ] Tests written first; `cargo test --features test-fakes -- <filters>` passes
- [ ] User-visible change has a scenario in `tests/scenarios/`
- [ ] `cargo xtask verify affected` passes (no secrets on disk, no error logs, no extra STS/op calls, clean stdout)
- [ ] `cargo xtask branch-check` passes
- [ ] `.agent/features/`, `AGENTS.md`, `README.md` updated where structure or behavior changed

## Not verified

<!-- Anything the fakes cannot reach (real keychain, real AWS, browser, TTY)
     and what you did instead, if anything. -->
