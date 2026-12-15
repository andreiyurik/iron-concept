---
status: proposed
type: decision
---

# ADR 0044 — A web editor of edit operations, with no canvas engine

## Context

Binding a drawing to tags is slow by hand, and the engineer IRON serves
works in a GUI. The two deferred rows this decision removes —
click-to-bind ("the first integrator… reports binding… as the time sink")
and the visual editor ("an integrator who would pay for it, or three who
ask") — have **not** fired as written: no integrator has paid or asked.
The product owner decides they are treated as fired, because IRON's target
user, the automation engineer, works in a GUI. That follows the precedent
of [ADR 0039](0039-the-automatic-operator.md). The risk is building for a
user nobody has met, so the first phase is a prototype that can reverse
this ([vision/editor.md](../vision/editor.md)).

The research and what it did not verify are in
[vision/editor.md](../vision/editor.md). The decisive finding: no engine
edits an existing SVG in place and writes it back byte-preserved; each owns
a model or re-serializes, and a file in Git that is the truth
([beliefs](../vision/beliefs.md)) rules those out.

## Decision

- **A route of the existing Svelte shell, served only by `iron dev`, with
  no canvas engine and no diagram library.** It draws the mimic with the
  same `Mimic` component the operator screen uses, fed by the simulator, so
  editor and runtime share one renderer by construction. Selection handles,
  guides, and the grid are an overlay that is never saved.
- **The file is the document; the browser never serializes it.** A
  completed gesture becomes one request of the existing closed set `set` /
  `add` / `remove`, extended from YAML to mimic files
  ([config-lifecycle.md](../specs/config-lifecycle.md#edit-operations-on-a-mimic)).
  `iron-core` splices bytes, validates the project, and writes only a valid
  result; the watcher reloads it. Each request carries the hash of the
  content it was based on, so a file changed by a text editor, Git, or an
  agent is refused as stale ([api.md](../specs/api.md#the-iron-dev-editor)).
  Undo is a session stack of inverse edits through the same operations; Git
  is the durable history.
- **Crate graph, to be confirmed by the prototype.** Runtime crates do not
  depend on `iron-core` ([ADR 0029](0029-config-model-crate.md)), so the dev
  server receives the edit function by injection from `iron-cli`, as the
  registry receives the probe in the other direction
  ([ADR 0037](0037-commissioning-probe.md)). The lossless, position-aware
  reading of SVG belongs in `iron-config`, the one crate using `quick-xml`;
  the operations stay in `iron-core`.
- **Security reuses what exists.** Dev-only endpoints (404 elsewhere, like
  `/api/v1/dev`), the `engineer` role under the session rules
  ([security.md](../specs/security.md#roles)), no command handle, never a
  deployed target (`REQ-CFG-009`). Remote and tablet use is a browser
  pointed at `iron dev` off loopback under the existing TLS and login rules.
- **The agent's path is the same operations**: an `edit` operation in the
  one registry arrives with the first phase that builds it.
- **Equipment templates are device types**, later: an optional symbol, an
  instance placed as one element, a faceplate derived from the type. Device
  types are not built (`REQ-TYP-001`), so this is its own phase and spec.

## Alternatives

- **maxGraph, Svelte Flow, JointJS, draw.io:** each owns a model (SVG is an
  export), so the file cannot be the truth and diffs are not minimal.
- **svg-edit:** re-serializes through its own canvas, fidelity unverified,
  its npm package carries an LGPL dependency; FUXA shows the outcome, a
  minified fork and a whole view stored as one JSON string.
- **tldraw** (production licence key), **Excalidraw** (React, own scene),
  **Moveable / Selecto** (no release since 2023), **libavoid-js** (LGPL) and
  **elkjs** (EPL, a layout engine) for pipes: a small own orthogonal router
  when pipes arrive.
- **A native Rust editor on egui or wgpu:** the two reference projects are
  0.46M and 1.3M lines with forked egui and winit and breaking upstream
  releases every few months; a second renderer (resvg) that differs from
  browsers in text; a second test stack; no remote or tablet use.
- **A Tauri shell:** installers, signing, and a WebKitGTK surface for no
  present need; deferred with a trigger ([deferred.md](../business/deferred.md)).

## Trade-offs

- Selection, snapping, handles, and later the router are our own code to
  write and test.
- Svelte 5 is less represented in model training data than React.
- The editor needs `iron dev` running.
- Nobody, including us, has measured 500 or more elements in any of these
  approaches; the prototype's frame-time numbers are **targets** until
  measured.
- An element addressed by position gains nothing stable until it has an `id`.

## Revisit when

- The prototype misses its exit criteria ([vision/editor.md](../vision/editor.md#phase-0--the-prototype)).
- No engineer other than the authors has used the editor on a real site by
  the end of its first phase: the owner's premise failed.
- Editing without `iron dev` (an offline machine) is required.
