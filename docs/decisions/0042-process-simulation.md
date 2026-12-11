---
status: proposed
type: decision
---

# ADR 0042 — Process simulation: generators that read other tags

## Context

Every simulator generator was a pure function of time, scan rate, and tag
path ([REQ-DRV-015](../specs/protocol-drivers.md#simulator-addressing)).
So `iron dev` showed independent random walks: start the pump and the
tank level went on wandering, flow did not move, and no trip could ever
follow from a cause. The demo that is supposed to convince a farm
integrator did not look like a plant, and a dashboard or a rule could not
be tried against a process that responds.

## Decision

- **Three generators whose operand is an expression** ([expressions.md](../specs/expressions.md)):
  `follow` (a first-order lag toward a value), `integrate` (an expression
  as a rate per second, clamped), and `calc` (the expression itself, for
  a bool such as a trip). Together they cover a level, a flow that
  ramps, a pressure that follows it, and a fault that follows both.
- **The one expression language, not a process mini-language.** The
  operand reads tags by path exactly as `derived:` does; parsing, typing,
  and evaluation are `iron-domain`'s. A second language would break the
  rule in [ADR 0012](0012-one-expression-language.md).
- **Determinism is kept by an evaluation order, not by dropping state.**
  A value is a function of the generator text, the sample index, and the
  values of the tags it reads at that sample. The simulator evaluates
  tags in dependency rank, so a tag always sees the same wake-up's
  value of what it reads. A cycle has no such order and is a validation
  error, which is also why a trip cannot stop the flow that causes it:
  in the example the tank clamps at empty while the pump keeps running.
- **Simulation only.** These generators feed acquisition under `--sim`
  and `iron dev`; they hold no handle to the Command Service and a
  device is never written. A command still moves its feedback tag as
  [command-path.md](../specs/command-path.md#in-simulation) says, and the
  process follows that tag.
- **Held values, before scaling.** The expression reads what the
  simulator holds for each tag, so a scaled tag is refused rather than
  mixing raw and engineering units.
- **Specified in [protocol-drivers.md](../specs/protocol-drivers.md#process-generators)**
  and pinned in `conformance/sim.yaml`; `--set` takes none of them.

## Alternatives

- **A scripted scenario language or a plant model file** — a second
  language and a new file, against the complexity budget.
- **Read last sample's values to allow cycles** — makes a result depend
  on wake-up timing, so the same project would differ between runs.
- **Latching state inside the simulator (a real trip)** — state the
  expression language deliberately lacks; revisit with the deferred
  stateful-expression item.
- **A physics library or an external plant simulator** — a dependency and
  a model nobody maintains for a small site.

## Consequences

- A project reads as one coupled process; the pump-station example now
  draws its tank down and trips dry in about two minutes of running.
- The first sample of a `follow` is its target, so a process starts at
  rest, not at a transient.
- A tag read from another edge's area has no value on this edge; its
  reader is `BAD` until it does.
- A stalled wake-up integrates over the elapsed samples with the inputs
  as last held, an approximation that is exact only for constant inputs.

## Revisit when

- A scenario needs a real latching trip or a delay, which needs state in
  expressions ([deferred.md](../business/deferred.md)).
- Process generators are needed in `iron test --sim` scenarios.
