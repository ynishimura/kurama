# How we decide what belongs in Kurama

[Vision](VISION.md) · [Roadmap](ROADMAP.md)

> Build something people would genuinely miss if it disappeared tomorrow.

## Five questions for a proposal

1. What recurring task would make someone choose Kurama again?
2. Which step, decision or source of uncertainty disappears?
3. Who authorizes the operation, what can the caller see, and what stays private?
4. Would polishing an existing path solve the same problem with less complexity?
5. Would we use this in our own daily work? What observation would change our minds?

Record the user, current workaround, smallest useful change, evidence and
one thing to defer. If the only evidence is that an API exists, start with
a user example before building an integration.

## Design the difficult moments first

- Show account, region, action, resource and duration before approval. Prefer
  narrow, short-lived authority. A caller-controlled flag is not proof of identity.
- Distinguish brokered reads from credential handoff. Minimize returned fields,
  errors and audit records. Test refusal and missing evidence with synthetic data.
- Keep keyboard operation predictable. Pair color with text, preserve focus,
  and show a next action after errors. The Kyoto night palette should make
  important details easier to find.
- Keep CLI, TUI and agent output consistent about what happened. Distinguish
  facts from guesses and show when an operation did not run.

## Example decision

A model-list preset saves a configuration step. A targeted diagnostic may
remove the need to copy an entire execution history. When developers repeatedly
struggle with the latter, prioritize the diagnostic. Revisit the preset if
setup becomes the observed bottleneck.
