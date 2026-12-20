# Product experiments

[Vision](VISION.md) · [Principles](PRINCIPLES.md)

This 90-day plan starts when the experiment begins. These are hypotheses,
not release commitments. Keep current behavior documented in the README.

| Window | Work | Evidence to move forward |
| --- | --- | --- |
| Weeks 1–2 | Reconstruct three anonymized investigations. Count manual steps, time and data shared. | A recurring question developers hesitate to delegate. Change the example if another problem occurs more often. |
| Weeks 3–4 | Prototype a 30-second demo with synthetic data. Show success, wrong account and insufficient evidence. | A new user can name the target, the evidence and what the agent received. |
| Weeks 5–8 | Try one bounded Step Functions read from [#60](https://github.com/ynishimura/kurama/issues/60). Review authorization against [#58](https://github.com/ynishimura/kurama/issues/58). | Tests show no cross-account read, raw execution payload, unfiltered cause or credential in the result or audit trail. |
| Weeks 9–10 | Polish setup, keyboard flow and recovery from refusal. | Measure first useful result separately from repeat use. Try for 60 seconds with prerequisites recorded. |
| Weeks 11–12 | Watch three developers compare equivalent incidents in alternating order. | Record correctness, median time, disclosure expectations and voluntary reuse. |
| Days 85–90 | Decide whether to continue, narrow or stop. | Publish the evidence, one next change and a list of deferred work. |

## Decision rule

A promising pilot means at least two of three developers choose Kurama again,
median repeat time falls by half and accuracy holds. Three people offer a
signal, not proof. A wrong-target read or sensitive disclosure blocks release
regardless of speed. If the pilot misses, identify the failed assumption
before adding scope.

Defer unrelated explorer expansion and reconsider provider presets
[#141](https://github.com/ynishimura/kurama/issues/141),
[#142](https://github.com/ynishimura/kurama/issues/142) and
[#143](https://github.com/ynishimura/kurama/issues/143) against observed needs.
Review priorities monthly and revisit the core hypothesis quarterly.
