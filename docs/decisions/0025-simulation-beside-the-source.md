---
status: proposed
type: decision
---

# ADR 0025 — A Tag's Development Simulation Lives Beside Its Source

## Context

`iron dev` must show a live dashboard for a project whose tags read real
devices. Until now the only ways to simulate a tag were a `sim://` source —
which replaces the real address, so the project no longer describes the
plant — or a `--set` per tag on the command line, which nobody can be
expected to type fifteen times. The greenhouse template, the five-minute
path's subject, had fifteen Modbus tags and no simulation at all.

The complexity budget forbids a new required file
([cli.md](../specs/cli.md)), and one fact belongs in one place
([AGENTS.md](../../AGENTS.md)).

## Decision

An optional tag field, `simulate`, holds a generator in the existing
grammar, without `sim://` — the same text `--set` takes:

```yaml
zone_1:
  air_temperature:
    source: modbus://gh_node_1/holding/0x0000
    simulate: "walk:24:0.5:18:32"
```

Under `--sim` (and so `iron dev`) a device tag reads its `simulate`
generator; `--set` overrides it; without `--sim` it is never read. It is
validated like a `sim://` source and refused on a derived tag and on a tag
whose source is already `sim://` ([protocol-drivers.md](../specs/protocol-drivers.md#simulating-a-device-tag)).

## Alternatives

- **A development section or file** (`config/dev.yaml` listing tag →
  generator). Optional, so within the budget, but it separates the fact
  "what this signal looks like" from the signal, has to be kept in step
  when tags are renamed or removed, and is a second place to look.
- **Infer a simulation from `range` and alarm limits.** Zero
  configuration, but a guess presented as data: a level that sweeps its
  whole range, a pump that toggles at random. Showing such a tag as
  `unknown` until someone says what it does is more honest
  (`REQ-CLI-005`).
- **Scenarios as the development source** (`iron dev --scenario`). A
  scenario is a timeline for a test with assertions, not a steady
  background signal; it stays the tool for `iron test --sim`, and playing
  one live is a later step.

## Trade-offs

- Production files carry development data. It is one line per tag, never
  read outside `--sim`, and visible in `iron explain`; we judge that
  cheaper than a second file.
- Generators are independent signals: a vent position cannot follow the
  temperature, a VPD input pair cannot be correlated. Correlated simulation
  would need a model, which is what scenarios and, later, plant models are
  for.

## Revisit when

- Projects routinely need correlated or event-driven simulation in `iron
  dev` (a tank that fills when its pump runs); that is the trigger for
  scenarios played live or a small plant model.
- Device types arrive ([device-types.md](../specs/device-types.md)): a
  type's points should be able to carry a default `simulate`, which this
  field must not get in the way of.
