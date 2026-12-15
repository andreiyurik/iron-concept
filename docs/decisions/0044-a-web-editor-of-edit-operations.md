---
status: proposed
type: decision
---

# ADR 0044 — A web editor of edit operations, with no canvas engine

## Context

Binding a drawing to tags is slow by hand, and the engineer IRON serves
works in a GUI. The three deferred rows this decision removes had these
triggers, quoted verbatim: click-to-bind, "The first integrator building
mimics for a real site reports binding, not drawing, as the time sink";
the visual editor, "An integrator who would pay for it, or three who ask";
configuration forms in the web UI, "A real engineer who will not edit YAML
and has no integrator to do it — observed, not assumed". None has fired as
written. The product owner stated on 2026-12-15 that they decide the return
conditions of all three are met: the automation engineer works in a GUI
and cannot reach a mimic without a way to enter tags (precedent:
[ADR 0039](0039-the-automatic-operator.md)). The risk is building for a
user nobody has met, so the first phase is a prototype that can reverse it.

Research and gaps: [vision/editor.md](../vision/editor.md). Decisive: no
engine edits an existing SVG in place and writes it back byte-preserved;
a file in Git as the truth ([beliefs](../vision/beliefs.md)) rules out the rest.

## Decision

- **A route of the existing Svelte shell, served only by `iron dev`, with
  no canvas engine and no diagram library**, drawing the mimic with the
  `Mimic` component the operator screen uses, so editor and runtime share
  one renderer by construction.
- **The file is the document; the browser never serializes it.** A
  completed gesture becomes one request of the existing closed set `set` /
  `add` / `remove`, extended from YAML to mimic files
  ([config-lifecycle.md](../specs/config-lifecycle.md#edit-operations-on-a-mimic)).
  `iron-core` splices bytes and validates; the dev endpoint writes only a
  valid result ([ADR 0045](0045-mimic-spans-and-the-injected-edit-function.md)).
  A request carries the hash of the content it was based on, so a file
  changed meanwhile is refused as stale ([api.md](../specs/api.md#the-iron-dev-editor)). Undo is a session stack
  of inverse edits through the same operations; Git is the durable history.
- **Crate graph, to be confirmed by the prototype.** Runtime crates do not
  depend on `iron-core` ([ADR 0029](0029-config-model-crate.md)), so the dev
  server receives the edit function by injection from `iron-cli`, as the
  registry receives the probe in the other direction
  ([ADR 0037](0037-commissioning-probe.md)). Position-aware SVG reading
  belongs in `iron-config`, the one crate using `quick-xml`; the operations
  stay in `iron-core`.
- **Security reuses what exists:** [api.md](../specs/api.md#the-iron-dev-editor).
- **Agents use the same operations** through an `edit` operation in the one
  registry, later. **Equipment templates are device types**, later, with
  their own spec (not built, `REQ-TYP-001`).

## Alternatives

Each, with licence, date, and disqualifying fact, is in the table of
[vision/editor.md](../vision/editor.md#engines-and-native-options-considered).

- **maxGraph, Svelte Flow, JointJS, draw.io:** each owns a model, so the
  file cannot be the truth and diffs are not minimal.
- **svg-edit:** re-serializes; FUXA shows the outcome, a minified fork and
  a view stored as one JSON string.
- **A native Rust editor:** a second renderer, a second test stack, no
  remote or tablet use.
- **A Tauri shell** (deferred, with a trigger in [deferred.md](../business/deferred.md)); **the rest:** see the table.

## Trade-offs

- Selection, snapping, handles, and later the router are our own code.
- Svelte 5 is less represented in model training data than React (our judgement, not measured).
- The editor needs `iron dev` running; nobody has measured 500 or more
  elements in any approach, so the prototype's numbers are **targets**.
- An element addressed by position gains nothing stable until it has an `id`.

## Revisit when

- The prototype misses its exit criteria ([vision/editor.md](../vision/editor.md#phase-0--the-prototype)).
- No engineer other than the authors has used the editor on a real site by
  the end of its first phase: the owner's premise failed.
- Editing without `iron dev` (an offline machine) is required.
