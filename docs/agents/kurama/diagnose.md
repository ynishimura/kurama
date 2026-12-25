## `kurama diagnose`: a failed Step Functions execution

`kurama diagnose ARN --json` and `diagnose_execution` use the local process
UID and the one role and machine in `[agent.step_functions]`. Only the ARN
is accepted. The tool must be named in `[mcp] tools` and is unavailable to
`--listen`. All clients running as the same OS user share that authority.
A denied request ends with `AGENT_POLICY_DENIED` before credential access. The
message says whether the section is missing, which key does not fit, or that the
ARN is of another state machine.
There is no confirmation override. No failure holds text that AWS or a
`credential_process` wrote:

| Code | Do this |
| --- | --- |
| `DIAGNOSIS_THROTTLED` | wait a minute, then call once more |
| `DIAGNOSIS_SESSION_EXPIRED` | call once more: every call asks for its own session |
| `MFA_TOKEN_UNAVAILABLE`, `MFA_PROVIDER_FAILED` | ask a person for an MFA code or a 1Password sign-in, as the hint says |
| `DIAGNOSIS_DENIED` | stop, and give the person the permissions the hint names |
| `STS_*`, `AWS_CREDENTIALS_MISSING`, `SECRET_UNAVAILABLE` | the role gave no session; ask a person to run the command in the hint, which shows why |
| `DIAGNOSIS_FAILED` | check the ARN and that the execution failed; it could not be verified |

For a synthetic `arn:aws:states:ap-northeast-1:123456789012:execution:Orders:failed`,
a linked `Charge` task can give `event_ids` of `[6,5,4,3,2]` and
`confidence` of `state_only`. The state does not prove a root cause.
Follow `next_check`. Never infer a state from missing, incomplete or
withheld evidence. No automatic log or Lambda lookups follow.

