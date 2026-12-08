---
status: proposed
type: decision
---

# ADR 0020 — The Persistent Edge Buffer: a SQLite Mirror Under the Memory Buffer, Committed Once per Sync Interval

## Context

The edge's store-and-forward buffer must survive a restart of the agent
(`REQ-EDG-021`, [specs/edge-agent.md](../specs/edge-agent.md#persistence)).
The target site is a farm or a greenhouse running IRON on a Raspberry Pi 4
or a mini-PC; power cuts happen there, and the Pi often boots from an SD
card. [ADR 0017](0017-edge-agent-structure.md) left the buffer in memory
and asked that the persistent one record whether SQLite or an append-only
file, and why.

Three forces pull against each other. Every message the server has not
acknowledged should survive; every `fsync` costs time and, on flash
storage, wear; and the buffer's policy — overflow, gap markers, refusals,
replay order — is already pinned by
[`conformance/edge.yaml`](../../conformance/edge.yaml) against a pure,
synchronous `Buffer`, and must stay one implementation.

## Decision

1. **The memory buffer stays the single source of policy; the store is a
   mirror under it.** `Buffer` records what changed — messages put,
   messages removed — and the agent hands those changes, with the pending
   gap marker and the covered time, to the store. A message put and removed
   between two commits (produced and acknowledged within one interval)
   cancels out and is never written. The conformance vectors keep driving
   the policy, including a restart (`Buffer::recover`).
2. **SQLite, through the workspace's existing `rusqlite` 0.41.1 with
   `bundled`** ([ADR 0018](0018-sqlite-historian.md)): no new dependency,
   the same SQLite on every target, the same build on aarch64. One table
   of messages keyed by the buffer's own id (which is the production
   order), one state row with the covered time, the clean-stop flag, and
   the pending gap. Numbers are stored as their IEEE-754 bits, so a value
   comes back bit for bit; a gap marker's areas are stored length-prefixed,
   so no area name can collide with a separator. Opening the store clears
   the clean-stop flag in the transaction that reads it. Schema version in `PRAGMA user_version`.
3. **Durability:** WAL with `synchronous=FULL`, both checked when the store
   opens, as for the historian. `PRAGMA locking_mode=EXCLUSIVE` is set
   before the first access: one agent owns the file, a second gets "busy"
   and runs memory-only rather than interleave commits, and SQLite then
   keeps the WAL index in heap memory instead of a `-shm` file
   ([SQLite: WAL without shared memory](https://www.sqlite.org/wal.html#noshm)).
4. **Commits are paced by a sync interval** (default 1s), at most one in
   progress, on a blocking thread (`tokio::task::spawn_blocking`); changes
   made while a commit runs go into the next one, and a failed commit's
   changes are merged into the next. There is no queue of batches to
   overflow: what waits is the coalesced change set, which never holds more
   than the buffer plus deletions of rows already on disk. A slow disk
   makes commits rarer and the durability window wider, never discards
   anything the overflow rules would keep, and is reported by
   `buffer.persistent`.
5. **Every commit records the covered time**, so a restart knows exactly
   from when it cannot vouch for anything, and covers that span up to its
   own start with a gap marker (`REQ-EDG-032`). That single rule covers
   both the edge's downtime and whatever a power cut lost in the window.
   `alarm_events_lost` is set unless the previous run recorded a clean stop.
6. **Recovery before acquisition:** `iron_edge::start` opens the store,
   rebuilds the buffer, adds the downtime marker, and commits once,
   synchronously, before the acquisition loop starts. A store SQLite calls
   corrupt or not a database, one that fails `quick_check`, one holding a
   row that does not decode, or one with a newer schema is renamed to
   `<path>.quarantined-<UTC ms>` (with its WAL) and replaced by an empty
   store; any other open failure leaves the file alone and runs
   memory-only, reported as `buffer.unavailable` and through
   `Running::buffer_store` with the error. Acquisition starts either way
   (`REQ-EDG-033`).
7. **A clean stop** (`Running::shutdown`) waits for the commit in progress
   and commits once more with the clean-stop flag. `Running::kill` aborts
   without that commit, which is how the tests simulate a power cut.

## Alternatives

- **An append-only segment file.** Sequential writes suit flash, and the
  bytes per message could be fewer. But acknowledgements delete from the
  middle of the log, so it needs tombstones, segment compaction, its own
  framing and checksums, torn-write recovery, and a versioned format — all
  new code that SQLite's WAL already provides and that would need its own
  test suite. The wear advantage is plausible, not measured; IRON has no
  measurement of either on any card. Rejected for now; it is the first
  thing to revisit if measurement shows the SQLite store wears cards.
- **SQLite as the buffer itself** (every push, hand-over, and acknowledgement
  a query). No mirror and no memory cost, but the policy would split between
  Rust and SQL, every operation would wait on the disk or need its own
  queue, and the vectors would have to run against a database.
- **One commit per message, or per acquisition batch.** The smallest loss
  window, but one `fsync` per batch whatever the link does — the write
  pattern the sync interval exists to avoid on SD cards.
- **`synchronous=NORMAL`.** In WAL mode SQLite then syncs only at
  checkpoints, so a commit that returned may still be lost on power loss
  ([SQLite: PRAGMA synchronous](https://www.sqlite.org/pragma.html#pragma_synchronous)).
  The window would depend on WAL size, not on time, and could not be stated.
- **A dedicated writer thread with a bounded queue of batches.** Equivalent
  durability, but it needs an overflow rule of its own for the queue, and
  under paused test time (`tokio::time::pause`) a thread outside the
  runtime lets virtual time race past its commits; `spawn_blocking` holds
  virtual time still while a commit runs, so the tests are deterministic.
- **A capacity in bytes on disk.** The spec's earlier wording bounded the
  disk by a watermark. The mirror holds exactly what the memory buffer
  holds, so one bound in messages serves both; a byte bound would need a
  size for every message kind in the policy, and is not needed until a
  site's disk is smaller than its buffer.

## Trade-offs

- The whole buffer is in RAM as well as on disk. The bound is in messages,
  not bytes, and the memory a full buffer takes has not been measured.
- Every interval commits at least the state row, even when nothing is
  pending: one small WAL append and one `fsync` per interval, so the
  covered time stays current. Raising the interval lowers that rate and
  widens the loss window by the same amount.
- `quick_check` runs at every start; its cost grows with the file, which the
  capacity bounds. Recovery reads the whole store into memory before
  acquisition starts.
- The durability the agent reports assumes the storage honours `fsync`. A
  card or SSD without power-loss protection can lose or damage data written
  shortly before a cut whatever SQLite asked for; quarantine keeps such a
  store from stopping the agent, but its contents are lost to the replay
  ([deployment.md](../specs/deployment.md#storage-wear)).
- The downtime marker is computed from the edge's clock. A clock that
  stepped back across the restart yields no marker; the historian's
  in-force period still bounds held values (`REQ-HIS-009`).
- A quarantined store yields no downtime marker, because the time it
  covered is unknown.

## Revisit when

- Write volume or card lifetime is measured on real hardware and the
  interval alone does not bring it within what the card is rated for: the
  append-only file is the first alternative.
- A site needs a buffer larger than it can hold in RAM: the store becomes
  the buffer and the policy moves under a trait both implement.
- The binary wires the edge (`iron server --role edge|all`): it must call
  `Running::shutdown` on SIGTERM so that deploys stop cleanly.
