# Kurama

> Let your agent call APIs without giving it your keys.

A developer responsible for several AWS accounts gets a failed workflow ARN.
They want to ask an agent what failed without copying production logs into
chat, handing over a shell session or wondering which account it inspected.

Our goal is for Kurama to show the target and requested operation, perform
only the authorized read, and return the smallest useful answer. The developer
should be able to check the evidence and see what was left out.

## The experience we want to earn

Given a failed Step Functions execution, show the account, region, failed
state when known, evidence for that conclusion and the next useful check.
If the evidence is missing, say so. If the account is wrong, stop before
reading. Make a refusal as understandable as a successful result.

This is a product direction, not a guarantee about every command today.
A process started with `kurama exec` can read credentials in its environment.
A brokered API call keeps the request credential inside Kurama, but a response
can itself contain secrets. Design and test both boundaries separately.

## What success looks like

A developer chooses Kurama again on the next incident, understands what the
agent could see, and reaches a correct answer faster. Start with AWS.
Add another provider when it solves a repeated problem just as well.

[Decision principles](PRINCIPLES.md) · [Experiments](ROADMAP.md) · [Current capabilities](README.md)
