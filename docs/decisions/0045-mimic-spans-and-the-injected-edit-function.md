---
status: proposed
type: decision
---

# ADR 0045 — Mimic spans from the one reader, and a pure edit function injected into `iron dev`

## Context

[ADR 0044](0044-a-web-editor-of-edit-operations.md) has `iron-core` splice
mimic bytes and the dev server receive "the edit function" from `iron-cli`.
Building it settled two things that ADR leaves open: where the byte
positions of an element come from, and what crosses the injection. The
behaviour is in [config-lifecycle.md](../specs/config-lifecycle.md#edit-operations-on-a-mimic)
and [api.md](../specs/api.md#the-iron-dev-editor).

## Decision

- **Spans come from the validator's reader.** `iron-config::mimic` drives
  `quick-xml` once per pass through one scan that hands every event its
  byte range; `read` (validation) and `document` (the element tree with
  spans) are both built on it. `quick-xml` 0.42 reports event positions but
  no attribute positions (its attribute iterator's state is crate-private),
  so the tree finds each attribute's name, value, and quote inside an
  opening tag `quick-xml` has already accepted, and pairs them in order
  with `quick-xml`'s own decoded values. A UTF-8 BOM is skipped by the scan,
  so positions count from the file's first byte.
- **The injected handle is a pure function**,
  `fn(&Files, &[serde_json::Value]) -> Result<Files, Report>` — the project's
  files and the request's edits in, the changed files or diagnostics out —
  as the probe is a `fn` in the other direction
  ([ADR 0037](0037-commissioning-probe.md)). `iron-cli` passes
  `iron_core::edit::apply_json` in every site's options; `iron-runtime`
  hands it to the API only under `iron dev`.
- **The dev endpoint owns the request; `iron-core` owns the edit.** A
  request changes one file, so one rename makes it all or nothing; requests
  over several files arrive with the P2 tag table and their own atomicity
  rule. The endpoint checks role, the base hash, and the mimic name grammar,
  and holds a lock across read, check, and write — it serialises the
  editor's own requests only, not other programs. It writes the new text to
  a file created exclusively (`create_new`, a random name, so no existing
  file or symlink is followed) beside the old one, with the old one's
  permission bits, hashes the file on disk again, and renames over it; the
  temporary file is removed on every failure. The directory is not fsynced:
  a dev tool on a working tree, where Git is the durable copy. `iron-core`
  parses, applies, reads back, and validates, and touches no disk. The
  written file comes only from a `MimicName`, never a client path.

## Alternatives

- **Positions by pointer arithmetic on `quick-xml`'s borrowed slices:** works
  only while every value is borrowed, which the API does not promise.
- **A second XML parser with positions** (`xmlparser`, `roxmltree`): a
  second reader that could accept what the validator refuses.
- **`iron-core` writing the files:** the function would need the project
  path and the lock, and could no longer be a plain `fn` tested on `Files`.
- **A trait object in `iron-server`:** nothing to hold but one function.

## Trade-offs

- The attribute scan is our code, ~30 lines; it runs only on tags
  `quick-xml` accepted, and the count of attributes must match its count.
- An edit reads the whole project from disk, as validation needs it.
- A program writing the file between the last hash and the rename is
  overwritten ([api.md](../specs/api.md#the-iron-dev-editor)).

## Revisit when

- `quick-xml` exposes attribute positions: drop the scan.
- An editor needs the edit without `iron dev`
  ([ADR 0044](0044-a-web-editor-of-edit-operations.md#revisit-when)).
