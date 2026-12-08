---
status: draft
type: spec
depends-on: [transport, tag-model, expressions, alarm-engine, edge-agent, historian, read-write-separation]
---

# Tag Engine

The server's READ core: what the server knows about every tag right now,
the derived tags only the server can compute, the one consumer of the
transport's data, and how changes reach whoever watches them — the UI
fan-out, the [alarm journal](alarm-engine.md#the-alarm-journal), and
notification. It is built as the `iron-server` library
([ADR 0019](../decisions/0019-alarm-journal-store.md)); the `iron server`
role wires it to the edge, the transport, the historian, and HTTP
([deployment.md](deployment.md#the-single-process-role),
[ADR 0021](../decisions/0021-http-stack-and-runtime-wiring.md)).

The tag engine is a READ-path component. It is given the transport's
`DataReceiver` and nothing that can send a command
([ADR 0015](../decisions/0015-transport-crate-and-capability-handles.md)),
and the crate graph check of `REQ-RWS-001`
([read-write-separation.md](read-write-separation.md)) covers it.

## Current state

The current state of a tag is the last thing the server knows about it:
`value` (absent when the tag has no value), `quality`, `ts`, and
`clock_suspect`, exactly as the sample carried them
([transport.md](transport.md#fields)). A tag the server has received no
sample for since it started has no current state; a consumer shows it as
unknown.

- The current state MUST follow the historian's rule for the value in
  force (`REQ-HIS-009`), so that the live view and history agree on what
  is unknown: a tag's state becomes **unknown** once server time reaches
  its `ts` plus the tag's in-force period, or when a gap marker for its
  area with `from` at or before now and `to` later than its `ts` arrives,
  and it stays unknown until a later sample. Subscribers are told when a
  tag becomes unknown; server-derived tags and `suppressed_when` treat an
  unknown tag as having no value. `REQ-ENG-013 unit`

- The current state of a tag MUST be the received sample with the latest
  `ts`. A sample whose `ts` is not later than the current one — a
  duplicate, a replayed sample, or a late one from another lane — MUST NOT
  change it; the historian stores it all the same. `REQ-ENG-001 unit`
- `clock_suspect` MUST be held and passed on as part of the current state,
  never dropped: a consumer that shows a value shows whether its timestamp
  is trusted. `REQ-ENG-002 unit`
- A sample for a tag the server's configuration does not define, other than
  a system tag (`_iron.<edge id>.…`), MUST be counted and not held
  ([transport.md](transport.md#session), config-hash mismatch). `REQ-ENG-003 unit`

The state is a map keyed by tag path; an area is a natural shard, because
every area has one owner. No throughput or memory figure is claimed: the
architecture's numbers are **targets** until the scaling benchmark runs
([architecture.md](architecture.md#scaling-design)).

## Server-derived tags

- The server MUST evaluate exactly the derived tags no edge evaluates: a
  derived tag is the edge's when that edge owns the tag's area and acquires
  or evaluates every tag its expression references (`REQ-EDG-017`), and the
  server's otherwise. Ownership comes from the same configuration that
  builds the transport ([transport.md](transport.md#addresses)). `REQ-ENG-004 unit`
- After applying a batch of received samples, the server MUST evaluate
  each server-derived tag whose inputs' current state the batch changed,
  directly or through another derived tag, exactly once, in dependency
  order (`REQ-EXP-003`), from the inputs' current state. Quality follows
  `REQ-EXP-007`; an input with no current state counts as `BAD`; a
  computation with no value is `BAD` with no value (`REQ-EXP-006`); a
  value outside the tag's `range` is `UNCERTAIN` (`REQ-TAG-012`). The
  result is `clock_suspect` when any input's current state is. `REQ-ENG-005 unit`
- A server-derived result MUST be timestamped with the latest `ts` among
  its inputs' current states — the moment that combination of values
  became current. When that is not later than the tag's last result, the
  result is stamped one millisecond after it and marked `clock_suspect`, as
  at the edge (`REQ-EDG-018`), so the tag's timestamps strictly increase
  and no two results share an identity. `REQ-ENG-006 unit`
- Every result MUST pass alarm detection (`REQ-ALM-009`) and then the
  publish filter with the tag's `deadband` (`REQ-EDG-001` to `REQ-EDG-004`,
  `REQ-EDG-019`). A result the filter publishes becomes the tag's current
  state and is stored like a received sample. `REQ-ENG-007 unit`

## Intake

The transport acknowledges a data message only when the server has
accepted it (`REQ-TRN-008`), and *accepted* means durably stored
([historian.md](historian.md)). More than one component consumes the same
data — the historian, the alarm journal, the tag engine — and only some of
them are durable, so the server composes them in one place.

- The server MUST have exactly one consumer of the `DataReceiver`, the
  intake. For each batch it takes, the intake applies the batch to the tag
  engine, writes the received messages and the messages the engine produced
  (server-derived samples and alarm events) to every durable store, commits
  the alarm journal, and only then acknowledges every delivery of the
  batch. No component acknowledges on its own. `REQ-ENG-008 integration`
- Subscribers and notification hooks MUST be told about a batch only after
  it is committed: nothing is pushed or notified that a crash could still
  lose. A direct read of a tag's current state may already see a batch
  whose commit is in progress. A new subscription's snapshot is taken
  between commits, never during one, and the subscription is registered
  before the next batch is told: subscribing may wait for a write in
  progress, and no change falls between the snapshot and the first
  update. `REQ-ENG-009 integration`
- The durable writes MUST NOT run on an asynchronous task and MUST NOT hold
  the lock that guards the current state: reads of the current state,
  subscriptions, and the rest of the runtime keep running while a store
  commits or retries. A store that reports itself busy is retried, as the
  historian's own consumer retries it (`REQ-HIS-007`), before the write
  counts as failed. `REQ-ENG-014 integration`
- A failed write MUST acknowledge nothing of its batch and end the intake
  with the error. The engine has already applied the batch, so the role
  restarts with a fresh engine rather than continue; the unacknowledged
  messages are still in the edges' buffers and arrive again. `REQ-ENG-010 integration`
- The historian is one of the durable stores: its `Storage::write` is the
  commit that gates the acknowledgement, exactly as in the historian's own
  consumer `persist` (`REQ-HIS-007`), which the intake replaces in the
  server role rather than runs beside — there is one consumer. The engine,
  subscribers, and notification hooks observe; none of them gates.
- Duplicates and late messages are accepted like any other once their batch
  commits: each store decides what a duplicate changes (`REQ-HIS-005`,
  `REQ-ALM-010`, `REQ-ENG-001`).

After a restart the engine holds no current state; it fills as samples
arrive, and every tag that is still being acquired arrives within the
edge's heartbeat interval (`REQ-EDG-004`). The alarm journal resumes from
its own store (`REQ-ALM-021`).

## Subscriptions

What the UI fan-out, and anything else that watches the server, builds on.
A subscription names the tags it wants and whether it wants alarm changes.

- A new subscription MUST first receive the current state of each tag it
  names that has one, and, when it wants alarms, the state of every
  alarm; after that, every change. `REQ-ENG-011 unit`
- The engine MUST never wait for a subscriber. Each subscription holds at
  most one pending update per tag and one per alarm: an update for a key
  that is already pending replaces it in place and is counted as
  coalesced, and the subscriber sees how many updates of that key it
  missed. A slow subscriber therefore receives the latest state of
  everything it watches, never a stale queue, and its backlog is bounded
  by the number of keys it watches. `REQ-ENG-012 unit`
- Pending updates are delivered in the order their keys first became
  pending. A subscription whose receiver is gone is removed at the next
  change.

The real-time WebSocket built on this is read-only (`REQ-RWS-007`); its
protocol is in [api.md](api.md#the-websocket).
