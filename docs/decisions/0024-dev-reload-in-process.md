---
status: proposed
type: decision
---

# ADR 0024 — `iron dev` Reloads by Restarting the Site Inside the Process, Watched by Polling

> **Amended by [ADR 0046](0046-a-mimic-change-is-applied-in-place.md):** a
> change of mimics alone is swapped in place, and the editor applies its own
> write instead of waiting for the poll.

## Context

`iron dev` applies a saved configuration without a restart
([cli.md](../specs/cli.md#iron-dev)). Two things have to be chosen: how a
running site takes a new configuration, and how the process notices that
a file changed.

The single-process site (`iron server --role all`,
[ADR 0021](0021-http-stack-and-runtime-wiring.md)) is wired once at start:
the edge's plan, the in-process transport's ownership and config hash, the
tag engine, the alarm journal's slots, the historian's per-tag in-force
intervals, and the API's view of the project are all built from one
`Project`. None of them has a "replace the configuration" operation, and
giving each one would spread apply logic across six crates, each with its
own half-applied states to get right. A configuration apply is also
specified to be atomic: a target runs the old configuration or the new one,
never a mixture ([config-lifecycle.md](../specs/config-lifecycle.md)).

## Decision

1. **A reload is an orderly shutdown and start of the site inside the same
   process.** The watcher validates the files, applies the `--set`
   overrides, and builds the edge plan first; only a candidate that passes
   all three replaces the running site. The old site then shuts down in the
   order `REQ-DEP-005` fixes — WebSockets closed, acquisition stopped, every
   message the edge handed over stored and acknowledged, databases closed —
   and the new site opens the same historian, alarm journal, and edge buffer
   files. Nothing acknowledged is lost (`REQ-CFG-001`), and the alarm
   journal carries its state over ([ADR 0026](0026-alarm-state-across-an-apply.md)).
2. **The listening socket outlives the sites.** `iron dev` binds once and
   hands each site a duplicate of the socket; a browser connecting during
   the reload waits in the kernel's backlog instead of being refused.
   WebSockets are closed with 1012 (service restart); the dashboard
   reconnects at once, reads the tag list again, and subscribes.
3. **The dev status travels beside the sites, not inside them.** One
   `watch` channel owned by the watcher carries the running generation and
   the current diagnostics; every site's API reads it, so an invalid save
   reaches the browser without touching the running site.
4. **A configuration that validates but does not start is not fatal.** If
   stopping the old site or starting the new one fails — the environment,
   not the files: a data directory that became unusable, a database that
   cannot be opened — the last valid configuration is started again on the
   same listener and the failure is shown like a refusal; the dev status
   keeps the generation that actually runs. If that restart fails as well
   there is nothing left to serve, and `iron dev` exits with both errors.
5. **What the edge buffer still holds is replayed into the new
   configuration, as after any restart (`REQ-EDG-021`).** A clean shutdown
   hands over almost everything, but a message acquired and not yet handed
   over stays in the buffer. A replayed sample of a tag the reload removed
   or renamed is stored in the historian under the name it was acquired
   with — it is a true record of the old configuration — while the tag
   engine ignores it, so it never appears live. A sample of an area the new
   configuration no longer has is refused by the transport and counted in
   `_iron.<edge>.link.refused`. A replayed alarm event for a removed alarm
   is counted as unknown by the journal. Nothing is dropped silently, and
   nothing from the old plan reaches the live view.
6. **The watcher polls.** Every 250 ms it reads the files `iron validate`
   reads and compares their contents with the previous read.
   A change is acted on when two reads agree and a full poll interval lies
   between the end of the first and the start of the second — measured
   between the reads themselves, not the timer's ticks, which a slow read
   or a reload can bunch together — so a burst of writes is one change.
   The configuration validated and applied is the snapshot that agreed:
   the bytes are read once, compared, and parsed; a snapshot whose
   [config hash](../specs/config-lifecycle.md#config-hash) equals the
   running one, such as a comment-only save, is not reloaded. A save that lands
   during a reload is a new change and is applied by the reload after. It
   adds no dependency.

## Alternatives

- **Hot-swap each component's configuration in place.** No gap at all, but
  six crates grow an apply path, the edge and server could briefly
  disagree inside one process, and the intake path (shared with
  notifications) would need a concurrent-update story. Restarting reuses
  the startup and shutdown code that the rest of the system already proves.
- **Restart the whole process (`exec` itself, or a supervisor).** Simplest,
  but the port is released, the browser sees connection refused, and the
  dev status would need to be persisted to survive into the next process.
- **The `notify` crate (inotify, FSEvents, ReadDirectoryChangesW).**
  `notify` is not in `Cargo.lock` or the local registry; it would bring a
  platform backend per OS (inotify, kqueue/FSEvents, Windows) plus its own
  debouncer crate, and the classic event-watcher pitfalls — editors that
  save by rename, watched directories replaced by `git checkout`, network
  filesystems without events — need a fallback poll anyway. A project's
  configuration is small text; reading it four times a second costs
  little next to that.
- **Polling modification times instead of contents.** Cheaper, but mtime
  granularity is coarse on some filesystems and a touched-but-unchanged file
  would trigger a reload. Comparing contents makes "the files equal the
  running configuration" an exact test, which also clears the overlay when
  a broken edit is undone.

## Trade-offs

- A reload is not seamless: acquisition stops for the length of a shutdown
  and a start, the live feed reconnects, and the simulator's generators
  start again from their beginning (a `sine` restarts at its midpoint, a
  `walk` at its start). For a development loop on simulated data this is
  acceptable; for a production apply it would not be, and `iron deploy`
  will need its own decision.
- Polling reads every configuration file four times a second. On a large
  project (thousands of tags) this is still small, but it is not free; a
  project far larger than any we know of could notice it.
- A change is seen 250–500 ms after the save, plus the time of a shutdown
  and a start. These are design targets, not measurements.

## Revisit when

- `iron deploy` needs live applies on a running plant: the in-place apply
  this ADR declines becomes necessary there, and `iron dev` should then use
  the same path.
- A real project makes the poll visible in CPU use, or someone needs `iron
  dev` on a filesystem where reading every file is slow.
