## What changed

<!-- One paragraph. Link the issue. -->

## Impact

<!-- Paste `features`, `dependent_features` and `scenarios` from `cargo xtask impact`. -->

```json
```

## Verification

<!-- What the checks below cannot show: a run against a real service, a run on
     macOS (`cargo xtask verify affected`), a screen you looked at. Say how it
     ended; do not paste a report. -->

## Definition of done

- [ ] Existing implementation searched; no duplicate capability added
- [ ] Tests written first; `cargo test --features test-fakes -- <filters>` passes
- [ ] User-visible change has a scenario in `tests/scenarios/`
- [ ] Every check of this pull request passes
- [ ] `.agent/features/`, `AGENTS.md`, `README.md`, `docs/guide/` updated where structure or behavior changed

## Not verified

<!-- Anything the fakes cannot reach (real keychain, real AWS, browser, TTY)
     and what you did instead, if anything. -->
