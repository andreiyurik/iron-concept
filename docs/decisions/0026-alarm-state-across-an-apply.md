---
status: proposed
type: decision
---

# ADR 0026 — Alarm State Across an Apply: Kept, and Re-Evaluated Against the New Definition

## Context

`iron dev` applies a configuration every time a file is saved
([ADR 0024](0024-dev-reload-in-process.md)), so what happens to alarm state
across an apply is no longer a rare deploy-time question. The rules so far
said an alarm whose definition did not change keeps its state
(`REQ-CFG-003`) and that a changed one "is re-evaluated from `NORMAL`"
([config-lifecycle.md](../specs/config-lifecycle.md)).

Two facts of the implementation matter. The alarm journal restores every
configured alarm's state from its store on start. And alarm detection runs
in the edge, which started every detector as not active: after a restart a
condition that still held was reported as a fresh ACTIVE — re-annunciating
an acknowledged alarm and asking for a second acknowledgment — and a
condition that cleared while the site was down was never reported at all,
leaving the alarm active in the journal for good.

## Decision

1. **Every alarm that still exists keeps its state across an apply** —
   active, acknowledged, shelved, out of service — whether or not its
   definition changed (`REQ-CFG-011`).
2. **Its condition is re-evaluated against the new definition with the
   tag's next value.** In the single-process role the edge starts each
   detector from the journal: an alarm the journal holds active starts
   active (`REQ-EDG-034`). A condition that still holds produces no event
   and is not annunciated again; one that no longer holds — because the
   value moved, or the limit did — produces RTN, and the alarm follows the
   ISA-18.2 state machine from there.
3. **A removed alarm leaves the alarm list**; its history stays in the
   journal. A closing journal entry for it is not built yet.

## Alternatives

- **Reset a changed alarm to `NORMAL`** (the previous wording). It would
  annunciate the alarm again if its condition still holds, asking the
  operator to acknowledge something they already acknowledged, and it
  needs a definition fingerprint stored per alarm to tell "changed" from
  "unchanged" across a restart. In `iron dev`, where an alarm limit is
  tuned by saving the file a few times, every save would re-annunciate.
  An operator who acknowledged a high alarm at 38 °C has seen that the
  temperature is high; moving the limit to 36 °C does not tell them
  anything new.
- **Keep the edge's detectors starting inactive and accept the stale or
  repeated events.** That is what restarts did before; it breaks
  `REQ-CFG-003` in practice and leaves an alarm active forever when its
  condition cleared during a reload.

## Trade-offs

- An alarm whose meaning changed completely under the same name (a `high`
  whose limit moved from 38 to 3) keeps its acknowledgment if the new
  condition holds. Alarm names are levels (`low`, `high`, …), so a change
  of direction is a new name; within a level we accept this.
- Shelving and removal from service carry over a definition change; the
  operator's decision about the alarm stands until they revisit it.
- The edge needs to be told the journal's view at start. In the single
  process this is a function call; a separate edge needs it from the
  server over the transport, which is not specified yet — until then a
  separate edge starts its detectors inactive.

## Revisit when

- The NATS binding brings separate edges: the transport must carry the
  journal's active set to an edge at session start.
- Alarm rationalization ([alarm-engine.md](../specs/alarm-engine.md))
  introduces a management-of-change record that should force a
  re-acknowledgment for specific changes.
