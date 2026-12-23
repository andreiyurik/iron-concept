---
status: proposed
type: decision
---

# ADR 0020 — The Persistent Edge Buffer: a SQLite Mirror Under the Memory Buffer, Committed Once per Sync Interval

## Context

The edge's store-and-forward buffer must survive a restart
(`REQ-EDG-021`, [edge-agent.md](../specs/edge-agent.md#persistence)) on a
Pi or mini-PC where power cuts happen and the disk is often an SD card.
[ADR 0017](0017-edge-agent-structure.md) left the buffer in memory and
asked for this choice. Three forces pull apart: every unacknowledged
message should survive; every `fsync` costs time and flash wear; and the
buffer's policy is pinned by [`conformance/edge.yaml`](../../conformance/edge.yaml)
against a pure `Buffer` and must stay one implementation.

## Decision

1. **The memory buffer stays the policy; the store mirrors it.** `Buffer`
   records the messages put and removed, and the agent hands those changes,
   with the pending gap marker and the covered time, to the store. A
   message put and removed between two commits is never written. The
   vectors drive the policy, restart included (`Buffer::recover`).
2. **SQLite**, opened like every store ([ADR 0028](0028-one-way-to-open-a-store.md),
   profile `BUFFER`): one table of messages keyed by the buffer's id (the
   production order), one state row with the covered time, the clean-stop
   flag, and the pending gap. Numbers are stored as IEEE-754 bits; a gap's
   areas are length-prefixed. Opening clears the clean-stop flag in the
   transaction that reads it. The lock of `<path>.lock` lets one agent own
   the file — a second runs memory-only — while a backup can read it; until
   [ADR 0070](0070-backup-and-restore.md) SQLite's exclusive locking mode did
   the first and prevented the second.
3. **Commits are paced by a sync interval** (default 1 s), at most one in
   flight, on `spawn_blocking`; changes made meanwhile, or by a failed
   commit, go into the next. What waits is the coalesced change set, never
   larger than the buffer plus deletions, so a slow disk widens the
   durability window, discards nothing the overflow rules keep, and is
   reported by `buffer.persistent`.
4. **Every commit records the covered time**, one second before its batch
   was cut: a reading taken just before a batch can arrive just after it. So a restart covers the span
   up to its own start with one gap marker (`REQ-EDG-032`), downtime and
   power-cut loss alike; `alarm_events_lost` is set unless the previous run
   stopped cleanly.
5. **Recovery before acquisition:** `iron_edge::start` opens the store,
   rebuilds the buffer, adds the downtime marker, and commits once before
   acquiring. A corrupt, undecodable, failing, or newer store is renamed to
   `<path>.quarantined-<UTC ms>` with its WAL and replaced; any other open failure
   leaves the file alone and runs memory-only (`buffer.unavailable`,
   `Running::buffer_store`). Acquisition starts either way (`REQ-EDG-033`).
6. **A clean stop** (`Running::shutdown`) takes in arriving readings until the
   commit in flight ends, at least 100 ms, and commits once more with the clean-stop flag; `Running::kill` skips
   it, which is how tests simulate a power cut.

## Alternatives

- **An append-only segment file** — tombstones, compaction, framing, checksums, and torn-write recovery that SQLite's WAL already has; its wear advantage is plausible, not measured.
- **SQLite as the buffer itself** — splits the policy between Rust and SQL and puts the disk in every operation.
- **A commit per message or batch** — one `fsync` per batch whatever the link does, the pattern the interval avoids.
- **`synchronous=NORMAL`** — a returned commit may be lost until a checkpoint, so the window cannot be stated ([SQLite](https://www.sqlite.org/pragma.html#pragma_synchronous)).
- **A writer thread with a queue of batches** — needs its own overflow rule, and races paused test time where `spawn_blocking` does not.
- **A byte capacity on disk** — the mirror holds what memory holds, so one bound in messages serves both.

## Trade-offs

- The buffer is in RAM as well as on disk; a full buffer's memory is not
  measured.
- Every interval commits at least the state row (one small `fsync`), so
  the covered time stays current; a longer interval lowers the rate and
  widens the loss window equally.
- `quick_check` and the full read into memory run at every start, bounded
  by the capacity.
- Durability assumes the storage honours `fsync`; a card without
  power-loss protection can still lose recent writes, and quarantine keeps
  that from stopping the agent ([deployment.md](../specs/deployment.md#storage-wear)).
- A clock stepped back across a restart, or a quarantined store, yields no
  downtime marker; the historian's in-force period still bounds held
  values (`REQ-HIS-009`).

## Revisit when

- Measured write volume or card lifetime is too high for the interval
  alone: the append-only file is the first alternative.
- A site needs a buffer larger than its RAM: the store becomes the buffer
  behind a trait both implement.
- The binary wires the edge (`iron server --role edge|all`): it must call
  `Running::shutdown` on SIGTERM so deploys stop cleanly.
