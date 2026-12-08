---
status: proposed
type: decision
---

# ADR 0019 — The Server's READ Core as a Library, and the Alarm Journal in Its Own Store

## Context

The server needs a tag engine, server-derived tags, and the ISA-18.2 alarm
journal ([specs/tag-engine.md](../specs/tag-engine.md),
[specs/alarm-engine.md](../specs/alarm-engine.md)). The journal has to
survive a restart (`REQ-ALM-021`; the alarm state is part of the data
directory, [specs/operations.md](../specs/operations.md)). The historian,
in `iron-historian` ([ADR 0018](0018-sqlite-historian.md)), already stores alarm events by their
identity. Three choices had to be made: where the code lives, where the
journal is stored and how that relates to the historian, and who
acknowledges a transport delivery when several components consume it.

## Decision

1. **A library crate, `iron-server`, holds the READ core**: the tag engine,
   server-derived tags and their alarms, the intake, the alarm journal, the
   subscriptions, and the notification hook. It is a library because what
   turns it into the `iron server` role — the data directory, the
   historian, the tick schedule, HTTP and the WebSocket — does not exist
   yet; a binary now would be wiring with nothing to wire. The `iron`
   binary gains the role when those pieces do.
2. **The ISA-18.2 state machine is pure and lives in `iron-domain`**
   (`iron_domain::alarm_state`): applying an event, the operator actions,
   shelve expiry, suppression, annunciation, and the flood window. It does
   no I/O, so it is tested by `conformance/alarm-journal.yaml` without a
   database.
3. **The journal has its own SQLite file**, `alarms.db` in the data
   directory, through `rusqlite` 0.41.1 with bundled SQLite — the version
   the historian pins, so the workspace builds one SQLite. It runs in WAL
   mode with `synchronous=FULL`, like the historian, because an entry is
   acknowledged to the edge only after it commits. Two tables: the
   append-only journal and the current state of each alarm. The identities of applied events are the journal's own event entries,
   behind a unique index, so deduplication survives a restart without a
   second record.
4. **The boundary with the historian**: the historian stores what the edges
   and the server *detected* — alarm events, with retention under
   `alarms`. The journal stores what the alarm *management* did — state,
   operator actions with identity, shelving, suppression, flood, lost
   events — and deletes nothing in v1. Neither reads the other.
5. **One intake owns the `DataReceiver`.** Durable consumers implement a
   small `Store` trait (`write(&[DataMessage])`); the intake applies a batch
   to the engine, writes every store, commits the journal, then
   acknowledges, then tells subscribers and hooks. The historian joins as
   `HistorianStore`, a `Store` over its `Storage` that writes through the
   historian's own `write_retrying`, so its commit gates the
   acknowledgement, and a busy database is retried, exactly as in `persist`; in the server
   role the intake takes the place of `persist` rather than running beside
   it, because the transport has one receiver. `persist` stays for a
   historian-only setup.
6. **Notification is a hook, not a channel.** The journal hands each
   committed entry to every registered hook; a hook returns nothing. The
   Telegram channel, escalation, and retries are behind it, later.

## Alternatives

- **Journal tables inside the historian's database.** One transaction for
  events and journal would be atomic. Rejected: it couples two crates
  to one schema, their retention differs (the journal
  keeps everything, alarm events expire), and in plant mode the historian
  is TimescaleDB while the journal's needs are a few rows per alarm.
- **Rebuild alarm state on start from the historian's alarm events.**
  Rejected: operator actions are not events, so acknowledgment and shelving
  would be lost on every restart.
- **Each consumer reads the transport and acknowledges on its own.** The
  in-process binding has one receiver, and two acknowledgers would make
  *accepted* mean "one of them stored it".
- **The server binary now.** Rejected for the reason in decision 1.

## Trade-offs

- Two SQLite files are not one transaction. A crash after the historian
  commits and before the journal commits leaves the batch unacknowledged;
  it is delivered again, the historian keeps its first copy (`REQ-HIS-005`)
  and the journal applies what it had not (`REQ-ALM-010`). Correct, at the
  cost of a second write of the batch.
- Deduplicating an alarm event is an indexed lookup in the database, not a
  set in memory; alarm events are rare next to samples, and nothing here
  is measured.
- A failed write ends the intake instead of rolling the engine back: the
  engine's state is not transactional, and a restart is the simple honest
  recovery (`REQ-ENG-010`).
- `iron-server` needs Rust 1.89, as `rusqlite` does.
- The intake's locks are split so durable writes never block reads: the
  engine is locked only while a batch is applied, the stores and the
  journal commit on a blocking thread (`spawn_blocking`), and one commit
  lock keeps batches in order. The price is that a direct read of the
  current state can see a batch whose commit is still in progress; pushes
  to subscribers and hooks never do.
- The journal grows without bound in v1.

## Revisit when

Plant mode is built and PostgreSQL is available to the server — then decide
whether the journal moves there. Or a site's journal grows large enough to
need retention, or the scaling benchmark shows the journal's write on the
intake's path to matter.
