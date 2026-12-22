---
status: proposed
type: decision
---

# ADR 0046 — A change of mimics alone is applied in place, and the editor applies its own write

Amends [ADR 0024](0024-dev-reload-in-process.md).

## Context

ADR 0024 applies every saved change by restarting the site inside the
process. For the mimic editor ([ADR 0044](0044-a-web-editor-of-edit-operations.md))
that made every gesture wait for the file watcher's poll and a restart: the
Phase 0 measurement found the editor unable to act for a median 709 ms after
each write, about 600 ms of it the poll and about 110 ms the restart and the
WebSocket reconnecting ([editor.md](../vision/editor.md#phase-0-measurement)).
A mimic is read by nothing but the API that serves it: the edge, the
transport, the intake, the historian, and the alarm journal never see one.

## Decision

1. **A change whose validated configuration differs from the running one
   in its mimics alone is swapped in place** ([cli.md](../specs/cli.md#iron-dev)).
   The API holds its mimics in one replaceable cell, and the project it
   holds keeps none, so nothing else can read a stale copy. The watcher
   replaces the cell, then publishes the new dev status — hash and
   generation — so a client that refetches on the `dev` message gets the
   new mimics. Every other change takes ADR 0024's restart, whose code is
   unchanged.
2. **"Alone" is decided on the validated model.** `Project::only_mimics_differ`
   destructures the project without `..`: a field added to `Project` does
   not compile until it is compared, so no new kind of configuration can
   slip past the restart. It errs toward the restart: declarations are
   compared with their positions, so a tag file whose lines merely moved,
   saved with a mimic, restarts.
3. **The editor applies its own write, and only it.** After the rename, the
   endpoint hands the loop the file and the text it wrote and waits; the
   loop prefers that request to its next poll and applies the written
   mimic over the files that run — never another file, which keeps its
   settle wait. It applies nothing if the mimic on disk is no longer that
   text, or if nobody waits for the answer any more, and marks the read as
   settled only when the disk holds exactly what runs. The answer says what
   happened and which dev status serves the text
   ([api.md](../specs/api.md#the-iron-dev-editor)); a request still
   waiting when its site begins to stop is answered at once, so it never
   holds the stop up.

## Alternatives

- **Hot-swap every component** — rejected in ADR 0024; still six crates of
  apply paths for changes that are rare while editing a mimic.
- **Decide on file names** (only `config/mimics/` changed) — a renamed tag
  that a mimic binds would validate the mimic against a model that does not
  run; comparing the model is exact.
- **Exclude mimics from the config hash** — the hash would no longer say
  which drawings a site serves.
- **Shorten the poll** — halves the wait, keeps the restart and the reconnect.

## Consequences

- An edit is served when its answer arrives; the editor takes the file's
  text from the answer, patches the drawn elements an attribute edit names,
  and reads the file again only when the dev status moves past the one it
  was answered.
- The edge's session and the Command Service keep the config hash the site
  started with ([cli.md](../specs/cli.md#iron-dev)): replacing it would stop
  commands for a mismatch that does not exist.
- The terminal says "applied in place"; the process log says `changed=screens`
  (dashboards are swapped the same way, [ADR 0054](0054-a-dashboard-is-a-list-of-widgets.md)).

## Revisit when

- Another file type is read by the API alone (a symbol library, a screen
  layout) and wants the same treatment.
- `iron deploy` applies to a running site: whether it may swap mimics in
  place is its own decision.
