---
status: proposed
type: decision
---

# ADR 0069 — On a real server an invented value is never GOOD

## Context

`iron server` without `--sim` ran the simulator for tags whose `source` is
`sim://` and published them `GOOD`. A project started from the `blank`
template has such a tag. On a real site the operator saw a living number
that no device measured, and a rule could act on it.

## Decision

- Without `--sim`, a `sim://` tag is published at best `UNCERTAIN`. Derived
  tags follow, and rules, which need `GOOD`, do not act on it.
- The start prints and logs the names of such tags and what to do.
- `GET /api/v1/tags` marks the tag `simulated`, so a screen can say why.
- `iron dev` and `--sim` do not change: there everything is invented, on
  purpose.

## Alternatives

- **Refuse to start.** A site being commissioned has some devices connected
  and some not; it would have to invent addresses to run at all.
- **`BAD` without a value.** The simulated tag would be useless beside real
  ones during commissioning, and its alarms could not be tried.
- **A warning of `iron validate`.** A `sim://` source is right for `iron dev`,
  and the validator does not know how the project will be run; a new
  project would begin with a warning.

## Trade-offs

- An alarm on such a tag is still evaluated, because `UNCERTAIN` samples
  are: an invented value can raise a real message. The start names the tag.
- A suppressing condition that reads such a tag does not hold.

## Revisit when

- A site is seen running for long with invented values nobody replaced.
