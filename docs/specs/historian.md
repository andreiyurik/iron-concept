---
status: draft
type: spec
depends-on: [tag-model, edge-agent, transport]
---

# Historian

One database for everything: time-series, alarm history, users, permissions,
audit. Two engines implement it: **SQLite** in the default single-binary
deployment and **TimescaleDB** — PostgreSQL with a time-series extension —
in plant mode ([deployment.md](deployment.md)). Rationale for TimescaleDB:
[decisions/0004-timescaledb.md](../decisions/0004-timescaledb.md); for the
SQLite engine's library, schema, and durability settings:
[decisions/0018-sqlite-historian.md](../decisions/0018-sqlite-historian.md).

> **Status:** the SQLite engine stores samples, gap markers, and alarm
> events, answers raw range queries and rollups, and applies retention. The
> TimescaleDB engine is specified, not built.

## The storage contract

Everything in this document except the sections marked *TimescaleDB* is a
requirement on **both** engines. Application code is written against the
contract; `iron-server` has one storage interface with two implementations,
and the same test suite runs against each.

| Requirement | SQLite | TimescaleDB |
|---|---|---|
| Idempotent insert on `(tag, ts)`, out-of-order accepted | ✅ | ✅ |
| LOCF reads, documented gaps, time-weighted aggregates | ✅ computed by IRON | ✅ |
| Rollups for long trends | Rollup tables maintained by `iron-server` | Continuous aggregates |
| Retention | Deletion by age, run by `iron-server` | Retention policies |
| Compression | — | Native |

The cost is stated plainly: rollups, retention, and time-weighted math exist
twice, once in IRON's code for SQLite and once as TimescaleDB features. The
shared test suite is what keeps the two from disagreeing, and the ceiling of
the SQLite engine is a **target until measured**
([architecture.md](architecture.md)).

The diagram below describes plant mode.

```
Traditional approach:              IRON:
  PostgreSQL  (config)        →     TimescaleDB (one database)
  InfluxDB    (time-series)   →     + in-memory tag state in iron-server for current values
  Redis       (current state) →
3 failure points, 3 sync paths     1 failure point, 0 sync paths
```

## Schema (core)

```sql
-- Hypertable, partitioned by time
CREATE TABLE samples (
  tag_id        integer          NOT NULL REFERENCES tags(id),
  ts            timestamptz      NOT NULL,   -- edge acquisition time, UTC
  value         double precision,
  quality       smallint         NOT NULL,   -- 0 GOOD / 1 UNCERTAIN / 2 BAD
  clock_suspect boolean          NOT NULL,
  PRIMARY KEY (tag_id, ts)                   -- dedup key for at-least-once delivery
);
SELECT create_hypertable('samples', 'ts');
```

- `(tag_id, ts)` is the identity of a sample; gap markers and alarm events
  have the identities of [transport.md](transport.md). Two messages with the
  same identity are the same message: the first one stored wins, and a later
  duplicate MUST be accepted and change nothing — not the stored row, not a
  rollup. `REQ-HIS-005 integration`
- Every tag type is stored as a double: `bool` as 0/1, and all integer types
  exactly, since none exceeds 32 bits. The storage contract returns doubles;
  the reader that knows the project restores the tag's declared `type`.
- A sample without a value, or whose number is not finite, MUST be stored
  with no value and quality `BAD`, whatever quality it arrived with — the
  same rule as an expression's non-finite result
  ([expressions.md](expressions.md)). `REQ-HIS-006 integration`
- Derived tags are stored like any other tag; the historian does not
  recompute them.
- Inserts MUST accept out-of-order timestamps — buffer replay after a network
  outage arrives late by design ([edge-agent.md](edge-agent.md)). `REQ-HIS-001 integration`
- Gap markers are stored with their identity and, for queries, as one lost
  interval per area. Alarm events are stored as received; the alarm journal
  (acknowledgement, shelving) is specified in
  [alarm-engine.md](alarm-engine.md) and is not part of this contract yet.
  Command audit records will follow the same conventions.
- The `clock_suspect` flag ([edge-agent.md](edge-agent.md#time)) is
  stored with the sample and returned with it. A sample is never
  restamped by the historian: one stamped before the clock was trusted
  is stored at its own time, marked. A clock step therefore never
  rewrites history; how the edge keeps a stepped clock from reordering a
  tag or an alarm is in [edge-agent.md](edge-agent.md#time), and the
  alarm journal orders its entries by arrival, not by timestamp.

### When a write is accepted

The edge's buffer releases a message only when the server has accepted it
([transport.md](transport.md), `REQ-TRN-008`). For data, *accepted* means
stored durably:

- The historian MUST report a batch as accepted only after the transaction
  that stored it has committed durably, so that a power loss after
  acceptance does not lose it: SQLite runs in WAL mode with
  `synchronous=FULL`; TimescaleDB commits with `synchronous_commit=on`. A
  failed write accepts nothing from its batch, and no message of that batch
  is acknowledged. `REQ-HIS-007 integration`
- Every message of a committed batch is accepted, including duplicates and
  messages the historian discards by the rules on this page (a sample older
  than the raw retention horizon). A message is never left unacknowledged
  for its content, because the edge would send it again forever.
- Writes are batched: the consumer takes what the transport has waiting, up
  to a bound, and stores it in one transaction. A write that finds the
  database busy (another connection is writing, for example maintenance) is
  retried a bounded number of times with growing pauses; it is not an
  error. Any other failure, or a database that stays busy, stops the
  consumer and reports the error. The server then ends the edge sessions
  whose deliveries were left unacknowledged, so the edges send them again
  in a later session ([transport.md](transport.md), `REQ-TRN-008`); until
  then they stay in the edge's buffer.
- What the consumer accepted, stored, recognised as duplicate, and
  discarded is counted and returned to its caller, so a discard is never
  silent.
- Every write transaction takes the write lock when it begins (SQLite
  `BEGIN IMMEDIATE`), so a concurrent writer makes it wait rather than fail
  after it has read; a query reads from one snapshot.
- The historian MUST refuse to open a database whose schema version is newer
  than the one it knows, with an error naming both versions; it never writes
  to a schema it does not understand. `REQ-HIS-008 integration`

### When the data disk is nearly full

History is what gives way when the data directory's disk fills: the
alarm journal, the notification queue, the edge buffer, and the other
stores share that disk, and alarms come first. The **reserve** is the
smaller of 1 GiB and a tenth of the file system; the historian's **room**
is the space the file system has available plus the free pages inside
`historian.db`, which SQLite reuses before it grows the file
([ADR 0040](../decisions/0040-an-untrusted-clock-and-a-full-disk.md)).

- While the room is below the reserve, or SQLite reports the disk full,
  the server MUST NOT store data in the historian and MUST NOT stop:
  each batch still reaches the tag engine and the alarm journal, and so
  the notifier, and is then acknowledged, its messages counted as not
  stored. The start of the gap below is the one exception. Any other failed
  write stops the consumer as above. `REQ-HIS-017 integration`
- While history is not stored, the server MUST publish
  `_iron.server.historian.full` as `true` and raise the alarm `full` of
  that tag: a priority-1 system alarm, held by the alarm journal like
  the delivery alarm (`REQ-NTF-027`) and notified like any priority-1
  alarm. When a write succeeds again the tag turns `false` and the alarm
  returns to normal, each with the batch or the once-a-second tick
  after the write that changed it; one `error` line logs the stop with the room and
  the reserve, one `info` line the resumption with the count this
  run did not store. A restart in between neither ends the alarm nor raises
  it again. `REQ-HIS-018 integration`
- The first write that succeeds again MUST store, in the same
  transaction, a gap marker for every edge, over its areas, from the
  earlier of the time history stopped and the oldest message not stored
  to the later of one millisecond before that write and the newest message
  this run did not store, so a trend shows the hole rather than a value carried
  across it (`REQ-HIS-003`); the alarm journal lost nothing, so the
  marker says no alarm events were lost. `REQ-HIS-019 integration`
- The start of that gap MUST be durable before the first message it covers
  is acknowledged. The server stores it in the historian as an **open gap**: a
  gap marker for every edge with no end yet, written below the reserve (a
  few small rows and a stale mark for each tag), once when history stops and again only if an older message is
  refused later or an edge's areas changed. From then on a query shows a gap
  from there to the end of its range, never the last stored value, whether
  the server runs on, stops, or is killed. A server that finds an open gap
  when it starts still counts history as not stored; the first write that
  succeeds, in that run or a later one, replaces the open gap with the closed
  one. When not even the open gap can be stored, nothing of the batch is
  acknowledged and the consumer stops. `REQ-HIS-020 integration`
- Retention keeps running and frees pages for reuse, so shortening the
  `raw` retention, or freeing space on the disk, lets history resume
  without a restart. The historian is not pruned to fit: what a site
  keeps is its retention policy, not the size of its disk.

## Report-by-exception semantics

Deadband filtering means the historian stores *changes*, not a sample per scan.
This has consequences every consumer must respect:

- **Reading a value at time T** = last observation carried forward (LOCF),
  for a bounded time: the most recent sample at or before T, as long as it
  is still in force (below). "No row at 14:23" does not mean "no data" — it
  means "unchanged since the previous row", but only until the edge was due
  to republish it.
- **Trend rendering** MUST draw stepped/LOCF interpolation between sparse
  points, not linear interpolation through gaps. `REQ-HIS-002 integration`
- **A real gap** (edge offline and buffer overflowed, or quality BAD) is
  distinguishable: gap markers from the edge agent and quality transitions are
  stored as rows. Trends MUST render documented gaps visibly, not paper over
  them. `REQ-HIS-003 integration`
- **Aggregates** (avg/min/max) over sparse data MUST be time-weighted, not
  row-weighted: a value that held for 50 minutes counts 50× more than one that
  held for one minute. `REQ-HIS-004 integration`

The heartbeat publish (max interval, default 60s, `REQ-EDG-004`) is what
makes the bound possible: a stable value is republished at least once per
heartbeat interval, so a tag that stops arriving has stopped, not stayed
the same ([edge-agent.md](edge-agent.md)).

### The value in force

The precise rule both engines implement, pinned down by the conformance
vectors in `conformance/historian.yaml`. Times are milliseconds; a gap
marker's interval `[from, to]` is inclusive and applies to every tag in the
areas it names.

- The value in force at time T MUST be the latest stored sample at or before
  T — its value and quality — unless that sample has lapsed or a gap hides
  it. It has **lapsed** when T is at or after its time plus the tag's
  in-force period: twice the larger of the edge's heartbeat interval and
  the tag's `scan_rate` (a heartbeat is published by the first scan result
  after the interval, so a stable value is republished within the sum of
  the two). A gap of the tag's area hides it when the gap could hide a
  sample between the two: `from ≤ T` and `to >` the sample's time. Then
  nothing is in force at T: the value is **unknown**, and it stays unknown
  until the next sample. A value never carries across a gap or past its
  in-force period. `REQ-HIS-009 integration`
- This is the case of an edge that has stopped: until it restarts and
  sends the gap marker covering its downtime (`REQ-EDG-032`), or for good
  if it never does or its buffer was lost (`REQ-EDG-033`), no gap marker
  arrives, and the in-force period is what keeps its last value from being
  drawn as if it still held.
- The heartbeat interval is a setting of the edge agent with a default of
  60s; the server reads the in-force period for each tag from the project
  (`scan_rate`) and that default.
- A sample inside a gap is a real observation and is returned, but it is in
  force at its own instant only.

### Raw range query

A raw query names a tag and a half-open range `[from, to)`. Its items are:

- one **value** item per stored sample with `from ≤ ts < to`: `ts`, the
  value or none, quality, `clock_suspect`;
- one **gap** item per gap of the tag's area that overlaps the range
  (gap `to ≥` range `from`, gap `from <` range `to`), with the gap's own
  bounds; an open gap ends at the range's `to`;
- when no sample is stored at exactly `from`, one leading value item at
  `from` marked **carried**, holding the value in force at `from` — absent
  when that value is unknown or the tag has no earlier sample;
- one **lapse** item at the time a value stopped being in force because its
  in-force period ended, when that is inside the range and before both the
  next sample and any gap that hides it.

The raw query MUST return exactly these items, ordered by time — a gap item
at its `from` — with a gap item before a value item at the same time. A
consumer draws each value as a step that lasts until the next item, a gap
item as a visible gap, a lapse and an unknown stretch as nothing; it never
interpolates. `REQ-HIS-010 integration`

## Rollups

Pre-computed rollups make long trends cheap — continuous aggregates in
TimescaleDB, rollup tables in SQLite:

| Zoom level | Source | Typical points |
|---|---|---|
| Last 1 hour | Raw hypertable | ≤3,600 |
| Last 24 hours | 1-minute aggregate | 1,440 |
| Last 7 days | 5-minute aggregate | 2,016 |
| Last 30 days | 1-hour aggregate | 720 |
| Last 1 year | 1-day aggregate | 365 |

A rollup is a series of **buckets** of one width — 1 minute, 5 minutes,
1 hour, or 1 day — aligned to the Unix epoch in UTC; a bucket covers
`[start, start + width)`. A 1-day bucket is a UTC day; buckets aligned to a
local time zone are not provided.

Each bucket MUST carry exactly these aggregates, computed from the step
function the value in force defines, never from row counts: `REQ-HIS-011 integration`

| Field | Meaning |
|---|---|
| `covered` | Milliseconds of the bucket during which a value of quality `GOOD` or `UNCERTAIN` was in force |
| `avg` | Time-weighted mean over `covered`: each value weighted by how long it was in force; none when `covered` is 0 |
| `min`, `max` | Extremes of every non-`BAD` value in force at any instant of the bucket, including the value carried in at its start and a sample inside a gap |
| `last` | The latest of those values; none when there is none |
| `count` | Stored samples with a timestamp in the bucket |
| `quality` | `GOOD` when `GOOD` values are in force for the whole bucket; `UNCERTAIN` when non-`BAD` values are, at least one `UNCERTAIN` or `clock_suspect`; otherwise `BAD` |

`quality` is the quality-degraded flag: any `BAD` value, gap, or unknown
stretch makes the bucket `BAD`, so a rollup never hides that the underlying
hour contained BAD data.

- A bucket exists once it has closed — its end is at or before the time
  rollups were last maintained — and something happened in it: a value was
  in force at some instant of it, or a sample is stored in it. A bucket in
  which nothing was in force and nothing is stored is absent, and a
  consumer draws it as unknown; no bucket exists before the tag's first
  sample. Each width is computed from the raw samples, not from a finer
  rollup.
- Maintenance does bounded work per run and resumes where it stopped, and
  it skips stretches with nothing in force, so a sample stamped decades in
  the past (an edge with an unset clock) costs no more than the buckets it
  fills.
- Late data invalidates what it changes. A new sample or gap with a time
  inside an already-computed bucket makes that bucket and every later one
  stale, and a query MUST NOT return a stale bucket: it returns the bucket
  computed from the raw data instead, until maintenance recomputes and
  stores it. A duplicate changes nothing and invalidates nothing. `REQ-HIS-012 integration`
- In SQLite, `iron-server` maintains rollups by recomputing stale and newly
  closed buckets; in TimescaleDB, continuous aggregates do it.
- One commit waits for the disk, and new samples wait for the write lock. SQLite
  maintenance MUST therefore put the work of many tags, averages and deletions
  alike, into shared transactions, begin no further tag in a transaction that
  has run for 50 ms, and leave the lock free for 25 ms after each that wrote something. `REQ-HIS-021 integration`

## Compression and retention

Compression is a TimescaleDB feature; the SQLite engine applies retention
only.

> **Design targets, not measurements.** TimescaleDB documents 8–12×
> compression on typical time-series workloads and millisecond-range queries
> on continuous aggregates. IRON will publish its own measured numbers when a
> prototype exists.

- *TimescaleDB:* raw chunks compress after a configurable age (default
  7 days).
- Retention is per-policy: raw data N months, 1-minute aggregates longer,
  daily aggregates indefinitely. Alarm and audit history follow their own
  (typically longer, sometimes regulatory) retention.

```yaml
# config/historian.yaml — optional; every key has a default
retention:
  raw: 90d              # samples and gap markers
  aggregates_1m: 90d
  aggregates_5m: 365d
  aggregates_1h: 1825d
  aggregates_1d: forever
  alarms: 1825d
  audit: forever
```

- `config/historian.yaml` is optional, and so is every key in it; the
  values above are the defaults. A period is a duration
  ([tag-model.md](tag-model.md#durations)) or `forever`. A calendar year is
  not a fixed length, so there is no year unit: two years is `730d`.
- A shorter period, in the file or in a new default, takes effect at the
  first maintenance, right after the start: older buckets are deleted for
  good, and a query for that far back has to ask for a wider rollup.
- `iron validate` MUST reject an unknown key, a period that is neither a
  duration nor `forever`, and a period of zero. `REQ-HIS-013 unit`
- `iron validate` MUST reject a raw retention shorter than one day: a 1-day
  bucket is computed from raw samples when it closes, so raw data must
  outlive the widest bucket. It warns when a coarser rollup is kept for
  less time than a finer one, since long trends would then lose their
  source before short ones do. `REQ-HIS-014 unit`

Retention runs as part of maintenance at a time `now`, after rollups have
been brought up to date, with the **raw horizon** `now − raw`:

- Retention MUST delete exactly this and nothing else: samples older than
  the raw horizon except, per tag, the one still in force at the horizon —
  and that one too when a gap makes the value at the horizon unknown; gap
  markers that ended before the horizon; buckets that ended at or before
  `now` minus their width's retention; alarm events older than
  `now − alarms`. A `forever` policy deletes nothing. `REQ-HIS-015 integration`
- Keeping the sample in force at the horizon is what lets a query that
  starts at the horizon still return the value in force there; a sample
  that has lapsed by the horizon is not in force and is deleted too.
- Deletions run in bounded batches in short transactions (`REQ-HIS-021`), so
  retention never holds the write lock long enough to stall ingest.
- A sample older than the raw horizon of the last retention run, a gap
  marker that ended before it, and an alarm event older than the last
  alarm horizon MUST be accepted and discarded rather than stored, and a bucket that starts
  before that horizon is final — never recomputed and never reported stale:
  its raw data is gone, and recomputing it would replace a correct rollup with a wrong one. `REQ-HIS-016 integration`
- `audit` is accepted and validated; nothing is deleted under it until
  command audit records are stored.

## Sizing reality check

10,000 tags at 1s scan rate is 315 billion *polls* per year — but after
deadband filtering the historian sees roughly a tenth of that, and compression
shrinks it further. A plant of this size fits a single mid-range server; this
is precisely the workload TimescaleDB is built for. The win over legacy
historians is not raw speed — it is that **the historian speaks SQL**: every
BI tool, every data scientist, every `psql` session can query it without a
vendor gateway.

The SQLite engine has no measured ceiling yet; the default deployment's
~2,000-tag scope ([deployment.md](deployment.md)) is a **target**, not a
measurement.
