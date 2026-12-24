---
status: proposed
type: decision
---

# ADR 0018 — The SQLite Historian: rusqlite with Bundled SQLite, WAL, and IRON-Computed Rollups

## Context

The default deployment is one binary with no services
([specs/deployment.md](../specs/deployment.md)); its historian is SQLite
behind the storage contract in [specs/historian.md](../specs/historian.md).
The engine has to store samples, gap markers, and alarm events
idempotently, report a write as accepted only once it is durable (the
transport acknowledges on that, `REQ-TRN-008`, `REQ-HIS-007`), answer
LOCF range queries and time-weighted rollups, and apply retention. It has
to build for a Raspberry Pi 4 (aarch64 Linux) as well as x86-64, and stay
inside one process. TimescaleDB, the plant-mode engine
([ADR 0004](0004-timescaledb.md)), is specified, not built; nothing here
may make adding it later harder than adding a second implementation of one
trait.

## Decision

- **Library: `rusqlite` 0.41.1 with the `bundled` feature**, default
  features off. Both `rusqlite` and `libsqlite3-sys` 0.39.1 are MIT
  licensed, compatible with IRON's Apache-2.0
  ([ADR 0005](0005-apache-2-license.md)); the bundled SQLite 3.54.1 is in
  the public domain. Bundling means the binary carries its SQLite: no
  system library to match on the Pi, the same SQLite version on every
  target, and WAL behavior tested against the version we ship.
  `rusqlite` 0.41.1 declares `rust-version = "1.89"`, so the workspace's
  minimum Rust version is raised to 1.89; the toolchain is pinned higher.
- **A crate, `iron-historian`.** `iron-domain` cannot hold it (no I/O),
  `iron-core` must not link SQLite into every CLI operation, and the
  transport crate is about the contract between roles. The crate holds the
  `Storage` trait, the `SqliteHistorian` implementation, and `persist`,
  the consumer of the transport's data receiver. A TimescaleDB engine will
  be a second `Storage` implementation; none exists now.
- **The semantics are pure and live in `iron-domain::history`**: the value
  in force, the raw query, bucket aggregation, and the retention policy
  type. The SQLite engine only fetches rows and stores results. The same
  functions are run directly against `conformance/historian.yaml` and,
  through SQLite, by the engine's tests — the start of the shared suite
  the storage contract asks for.
- **Durability:** WAL journal mode and `synchronous=FULL`, both checked
  after being set; the engine refuses to open if either does not take.
  With `synchronous=NORMAL`, SQLite's documentation says a WAL database
  stays consistent but may lose the most recent transactions on power
  loss — that would make the acknowledgement a lie. One batch is one
  transaction; the consumer acknowledges its messages only after the
  commit returns.
- **Concurrency:** every transaction that writes starts with
  `BEGIN IMMEDIATE`. A deferred transaction that reads first and writes
  later fails at once with `SQLITE_BUSY` (a stale snapshot, extended code
  517) when another connection committed in between, and the busy timeout
  does not apply to that case; an immediate one waits for the lock under
  the busy timeout instead. Queries read inside one transaction, so a raw
  or rollup query sees one snapshot. A write that still finds the database
  busy is retried by the consumer a bounded number of times.
- **Schema:** `samples (tag_id, ts)` as a `WITHOUT ROWID` table keyed on
  the identity, `INSERT OR IGNORE` for at-least-once delivery (first stored
  wins); tags mapped to integer ids with their area; gap markers stored
  under their transport identity and, for queries, as one interval per
  area; alarm events keyed on their identity; rollups per tag, width, and
  bucket start, with a per-tag, per-width progress mark and a per-tag
  "stale since" mark set by every newly stored sample or gap. Schema
  version in `PRAGMA user_version`; a newer one is refused before anything
  is written (`REQ-HIS-008`).
- **Rollups are computed from raw samples for every width** (1m, 5m, 1h,
  1d) during maintenance, for closed buckets only, and recomputed from the
  stale mark onward. A query that meets a stale bucket computes it from raw
  data rather than returning it (`REQ-HIS-012`). Buckets in which nothing
  happened are not stored; maintenance works in windows, skips stretches
  with nothing in force, stops after a bounded number of buckets per run,
  and commits per tag. Retention deletes in bounded batches, each its own
  transaction, using an index on `(width, start)` for rollups.
- **Batching** happens in the consumer: it takes what the transport has
  waiting, up to a bound (default 512), and writes it in one transaction
  on a blocking thread (`tokio::task::spawn_blocking`), so the async
  runtime never waits on `fsync`.

## Alternatives

- **`sqlx` (SQLite driver).** Async API and compile-time checked queries;
  dual MIT/Apache-2.0. Rejected: its SQLite driver runs the synchronous C
  library on a worker thread anyway, it brings a much larger dependency
  tree, and compile-time query checking needs a database or an offline
  cache at build time. It links `libsqlite3-sys` too, so it does not avoid
  the C build. It was not evaluated at a pinned version's source; this is
  a judgment from its documented design, recorded as such.
- **System SQLite (no `bundled`).** Smaller binary; but each target needs
  a matching `libsqlite3` to link against (a cross sysroot for aarch64),
  and the SQLite version would vary by distribution.
- **A pure-Rust embedded store (redb, sled, a Rust SQLite rewrite).** No C
  toolchain needed; but the contract names SQLite, `iron backup` and
  ad-hoc inspection want a format standard tools read, and the "historian
  speaks SQL" argument of the spec would be lost.
- **Rollups computed from the next finer rollup.** Cheaper per bucket, but
  min/max/last and the quality flag do not compose exactly across a
  carried value and gaps; computing each width from raw keeps one
  definition.
- **`synchronous=NORMAL` with a periodic checkpoint.** Faster commits;
  rejected because an acknowledged sample could be lost.

## Trade-offs

- The bundled build compiles SQLite's C source with the target's C
  compiler. Cross-compiling to `aarch64-unknown-linux-gnu` needs an
  aarch64 C toolchain (a cross `gcc`, or `cargo zigbuild`), not only a
  Rust target. CI therefore builds and tests the whole workspace natively
  on a 64-bit Arm runner (`ubuntu-24.04-arm`), the Raspberry Pi 4's
  architecture; that is a GitHub-hosted server, not a Pi, so it says
  nothing about the Pi's speed or its SD card. Cross-compiling from x86-64
  is not exercised.
- `synchronous=FULL` costs an `fsync` per batch. On SD cards this is the
  limiting factor for write throughput; batching is the mitigation. IRON
  has [measured](../status.md#measured) one laptop with an SSD, and no SD card.
- Rollup maintenance reads raw data again for every width; for long
  outages the recomputation after replay is proportional to the replayed
  span. Acceptable at the default deployment's target scale
  (~2,000 tags, [measured](../status.md#measured) on a laptop, a
  **target** on a Raspberry Pi).
- Rollup, retention, and time-weighted logic now exist in IRON's code; the
  TimescaleDB engine will need its own, kept equal by the shared vectors.
- One connection serves writes and queries; concurrent readers (an HTTP
  API) will need their own connections, which WAL permits.

## Revisit when

A measured workload shows the SQLite engine, or `fsync` per batch, to be
the bottleneck at the default deployment's scope; the aarch64 build cannot
be kept green; or the TimescaleDB engine shows that the `Storage` trait
leaks SQLite assumptions.
