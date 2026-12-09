---
status: draft
type: spec
depends-on: [tag-model, command-path, read-write-separation, config-lifecycle]
---

# Transport Contract

What the edge role and the server role say to each other, and what each may
assume about delivery. This contract is independent of the bus that carries
it. IRON has two *bindings* of it: an in-process channel (the default
single-binary deployment) and NATS JetStream
([ADR 0003](../decisions/0003-nats-jetstream.md)). Both MUST satisfy
everything on this page; application code is written against the contract,
never against a binding. `REQ-TRN-001 integration pending`

## Addresses

- A **tag address** is the tag's canonical dotted path
  (`zone_1.air_temperature`) — the same string in specs, the historian,
  dashboards, and expressions ([tag-model.md](tag-model.md)).
- The first segment of a path is its **area** (`zone_1`).
- A **site** is one IRON deployment; its id defaults to the project name.
- An **edge id** names one edge — the target in `config/deploy.yml` and
  `IRON_EDGE_ID` ([deployment.md](deployment.md)). It is one path segment, a
  lowercase ASCII letter followed by lowercase letters, digits, or `_`
  (`edge_01`), the grammar of a connection alias
  ([protocol-drivers.md](protocol-drivers.md#connections)), because it is a
  segment of the system tag paths that expressions reference by name.
- Every area is owned by exactly one edge. In the default deployment the one
  process owns every area. With several edges, each edge target lists the
  areas it owns in `config/deploy.yml`; `iron validate` MUST reject an area
  owned by two edges or by none. `REQ-TRN-002 integration pending`
- The reserved `_iron` area is the one exception: every edge publishes its
  own system tags under `_iron.<edge id>.…`
  ([protocol-drivers.md](protocol-drivers.md)).
- A binding MUST refuse a data message from an edge whose tag lies outside
  the areas that edge owns (its own `_iron.<edge id>.…` tags excepted), and
  MUST hand a command only to the edge that owns the command's area. Neither
  is a configuration the binding trusts the sender to respect. A gap marker
  is refused unless it carries the sending edge's own id, names at least one
  area, names only owned areas, and has `from` no later than `to`. `REQ-TRN-011 integration`
- A binding MUST refuse to start with an ownership configuration it cannot
  route by: an edge id listed twice or not a path segment, an area owned by
  two edges, the reserved `_iron` area listed as owned, or a heartbeat
  interval that is not a positive number of milliseconds. An edge agent
  likewise refuses to start with an edge id that is not a path segment. `REQ-TRN-018 integration`

## Message kinds

| Kind | Direction | Carries | Delivery |
|---|---|---|---|
| Sample | edge → server | tag, value, quality, timestamp | At-least-once, durable |
| Alarm event | edge → server | tag, alarm name, transition (ACTIVE / RTN), timestamp | At-least-once, durable |
| Gap marker | edge → server | areas, interval that was lost | At-least-once, durable |
| Command | server → edge | envelope defined in [command-path.md](command-path.md) | **At-most-once, never stored** |
| Command result | edge → server | command id, state, observed value, reason | At-least-once |
| Hello / welcome | edge ↔ server | identities, protocol version, config hash | Request–reply |
| Heartbeat | edge ↔ server | timestamps for clock-offset estimation | Request–reply |

Samples, alarm events, and gap markers are the **data** messages; commands
and command results are the **command** messages. They never share a
channel, a handle, or an authorization scope
([read-write-separation.md](read-write-separation.md)).

### Fields

Every timestamp is an integer count of milliseconds since the Unix epoch,
UTC. The names below are the field names of the encoding.

**Sample**

| Field | Meaning |
|---|---|
| `tag` | Tag address |
| `value` | Number or boolean; absent when the edge has no value to report (a `BAD` read) |
| `quality` | `GOOD`, `UNCERTAIN`, or `BAD` ([edge-agent.md](edge-agent.md)) |
| `ts` | Acquisition time assigned by the edge |
| `clock_suspect` | `true` when the edge's clock is not known to be right ([edge-agent.md](edge-agent.md), Time) |

**Alarm event**

| Field | Meaning |
|---|---|
| `tag` | Tag address the alarm is defined on |
| `alarm` | Alarm name within the tag (`high`, `low_low`, a state alarm's name) |
| `transition` | `ACTIVE` or `RTN` |
| `ts` | Time of the transition, after on/off delays ([alarm-engine.md](alarm-engine.md)) |

**Gap marker**

| Field | Meaning |
|---|---|
| `edge` | Id of the edge that lost the data |
| `areas` | Areas whose data is missing; at least one |
| `from`, `to` | The lost interval, inclusive |
| `alarm_events_lost` | `true` when alarm events, not only samples, fell in the interval |

**Command** — exactly the envelope in [command-path.md](command-path.md):
`id`, `command`, `value`, `issued_at`, `ttl` (milliseconds), `config_hash`,
`issuer` (`identity`, `role`).

**Command result**

| Field | Meaning |
|---|---|
| `id` | The command's id |
| `state` | `DELIVERED`, `EXECUTED`, `CONFIRMED`, `REJECTED`, `FAILED`, or `EXPIRED` — `ISSUED` exists only on the server |
| `observed` | Value read back after the write, when the protocol allows it |
| `reason` | Why the command was refused or failed (`ttl`, `duplicate`, `config_mismatch`, …); absent on success, except `readback_failed` on an `EXECUTED` whose read-back failed ([command-path.md](command-path.md#execution)) |
| `ts` | Edge time of the transition |

**Hello** carries `edge`, `protocol_version`, `config_hash`. **Welcome**
carries `site`, the `protocol_version` the session will run, and the
server's `config_hash`. **Heartbeat** request and reply carry the four
timestamps of one exchange (below).

### Identity

Every message the transport may deliver more than once has an identity;
two messages with the same identity are the same message, whatever else
they carry.

| Kind | Identity |
|---|---|
| Sample | `(tag, ts)` |
| Alarm event | `(tag, alarm, transition, ts)` |
| Gap marker | `(edge, areas as a set, from, to)` |
| Command result | `(id, state)` |

A command has no identity at the transport: it is never delivered twice,
and its `id` exists so the edge can reject a repeat
([command-path.md](command-path.md)).

## Guarantees

### Data (samples, alarm events, gap markers)

- The edge's local buffer is the source of durability
  ([edge-agent.md](edge-agent.md)). A message leaves the buffer only after
  the binding has acknowledged it.
- A binding MUST acknowledge a data message only once the server has
  accepted it, never on hand-off alone; a message whose session ends
  unacknowledged stays in the edge's buffer and is sent again in a later
  session. `REQ-TRN-008 integration`
- Delivery is at-least-once. Receivers MUST be idempotent: a sample's
  identity is `(tag, timestamp)`; an alarm event's identity is
  `(tag, alarm, transition, timestamp)`; gap markers and command results
  are keyed as in the identity table above. `REQ-TRN-003 integration`
- Per tag, the edge sends in timestamp order. Across tags, and after a
  replay, the server MUST accept any interleaving and any lateness. `REQ-TRN-004 integration`
- The edge sends on one of two **lanes**: *live* for messages produced now,
  *replay* for messages drained from its buffer. Messages one session sends
  on one lane MUST arrive in the order they were sent; nothing is promised
  about order across lanes or across sessions. `REQ-TRN-009 integration`
- **Replay must not starve live data.** While replaying a backlog the edge
  MUST keep sending current samples and alarm events at their normal
  latency; the backlog drains with whatever capacity remains. A binding
  makes this possible: a full replay lane never blocks the live lane, and a
  waiting live message is received before any waiting replay message. `REQ-TRN-005 integration`
- If the buffer overflowed, the edge sends a gap marker so the loss is
  recorded rather than invisible ([historian.md](historian.md)).

### Commands

- A command is delivered **at most once and is never stored by the
  transport**. If the owning edge has no live session at the moment of
  issue, the command is not delivered and its lifecycle ends in `EXPIRED`
  ([command-path.md](command-path.md)). There is no queue a command can wait
  in.
- A command that cannot be handed to a live session at the moment of issue
  MUST fail at once with a reason, never wait and never be queued. The
  reasons, and the final state the Command Service records for each: no
  edge owns the area (`REJECTED`, `no_owner`); the owning edge has no live
  session (`EXPIRED`, `edge_offline`); the edge's session is live but its
  command side has closed — its executor stopped while data continues
  (`EXPIRED`, `executor_offline`); the session cannot take another
  command right now (`EXPIRED`, `edge_busy`); `issued_at + ttl` has already
  passed (`EXPIRED`, `ttl`); the command's `config_hash` differs from the
  one the edge announced in its hello (`REJECTED`, `config_mismatch`). `REQ-TRN-013 integration`
- A command belongs to the session that was live when it was issued. A
  binding MUST discard a command that session has not yet received when the
  session ends, and MUST NOT deliver it to any later session; a new hello
  from the same edge ends the previous session. `REQ-TRN-012 integration`
- Nothing handed over disappears silently. When a session ends holding
  commands its edge has not yet received, the binding MUST produce, for
  each of them, exactly one command result `EXPIRED`. The reason is
  decided when the binding settles the command, not by which handle went
  first: `edge_offline` when the session ends (all of it, a lapsed
  heartbeat, or a new hello); `executor_offline` when the session's
  command side has closed and the session is otherwise still live at the
  next command sent, result read, status query, heartbeat, or data send. Later commands
  to a session whose command side has closed fail at once with
  `executor_offline`. The binding produces the result when it learns the
  outcome: at once for a closed session or a new hello; for a lapsed
  heartbeat or a closed command side, at the first of these that *starts*
  after it — a command sent, a result read, a status query, a heartbeat,
  or a data send. A read
  already waiting is not woken by the lapse — the binding keeps no timer
  — which is why the Command Service finalizes on its own deadline
  ([command-path.md](command-path.md)). An edge cannot report a result
  for a command it has not received. `REQ-TRN-016 integration`
- A command result is accepted only from the edge the command was handed
  to, and only while the command is **outstanding** — from hand-over until
  its final state is accepted (which states are final, including when
  `EXECUTED` is, follows the envelope's `awaits_feedback` —
  [command-path.md](command-path.md)), or until a retention time after
  `issued_at` passes. The retention (default 10 minutes) is never shorter
  than the longest command window — the longest TTL plus the grace window
  plus the longest `feedback_timeout` of any declared command
  ([command-path.md](command-path.md)), which the server derives from
  `config/commands/` when it builds the bus; a binding refuses to start
  with a shorter retention or a negative window. A result refused after
  retention is written to the edge's process log; the Command Service has by then
  recorded `outcome_unknown` for that command, never `EXPIRED`, so the
  operator was not told the write did not happen. A `CONFIRMED` result for a command that
  does not await feedback is refused.
  A binding MUST refuse any other result back to its sender, and MUST
  acknowledge and drop a result whose identity it has already accepted.
  The number of outstanding commands per edge is bounded (default 1024);
  when the bound is reached a new command fails at once as `edge_busy`. `REQ-TRN-017 integration`
- The transport never retries a command. Re-issuing is an operator action
  and produces a new command id.
- Only the Command Service can send a command; only the owning edge can
  receive it ([read-write-separation.md](read-write-separation.md)).
  An implementation gives the right to send commands and the right to
  receive data as separate handles; holding one never yields the other
  ([ADR 0015](../decisions/0015-transport-crate-and-capability-handles.md)).

### Session

- An edge opens a session with a hello carrying its edge id, the transport
  protocol version, and its **config hash**
  ([config-lifecycle.md](config-lifecycle.md)). The server answers with its
  own.
- A protocol version the server does not support MUST fail the session with
  a diagnostic, not degrade silently. `REQ-TRN-006 integration`
- A hello from an edge id the server's configuration does not know MUST
  fail the session with a diagnostic naming the edge. The server counts such
  hellos; it keeps no record per unknown id, so a stream of invented ids
  costs it nothing. `REQ-TRN-010 integration`
- A **config-hash mismatch does not stop data**: samples for tags both sides
  know are accepted, samples for unknown tags are dropped and counted, and
  the server raises a visible system alarm naming the edge. Commands to a
  mismatched edge are refused. Reading degrades; writing stops.
- Heartbeats are request–reply and carry timestamps from both ends: `t0`
  edge send, `t1` server receive, `t2` server reply, `t3` edge receive. The
  edge's estimate of its clock offset from the server is
  `((t1 − t0) + (t2 − t3)) / 2`, rounded down to a whole millisecond; an
  edge MUST compute it exactly so. Command TTL is evaluated with that
  estimate ([command-path.md](command-path.md)). `REQ-TRN-015 integration`
- A session with no successful heartbeat for 3 intervals (default interval
  2s) MUST be treated as dead: the server marks the edge offline, commands
  to it fail at once as `edge_offline`, and the edge's next use of that
  session fails so that it opens a new one. A hello counts as a heartbeat. `REQ-TRN-014 integration`

## Bindings

### In-process (default deployment)

Edge and server roles run in one process and exchange the same message
types over bounded channels, without encoding them. Durability comes from
the same local buffer; there is one clock, so the offset is zero; the
config hash is trivially equal, because both roles read the same files.
The edge's offset estimate is zero from the hello on, so a command can be
checked against its TTL before the first heartbeat.

What each binding provides for the guarantees above:

| Guarantee | In-process | NATS JetStream |
|---|---|---|
| Acknowledgement (`REQ-TRN-008`) | The server's intake acknowledges each message once every durable store has committed it ([tag-engine.md](tag-engine.md#intake)) | The stream has stored the message |
| Lanes (`REQ-TRN-005`, `REQ-TRN-009`) | Two bounded channels; the consumer takes live first | Separate publishers per lane; live is never queued behind replay on the edge |
| Area ownership (`REQ-TRN-011`) | Checked on every send against the deploy configuration | Subject permissions per edge identity ([security.md](security.md)), and the same check on receipt |
| Commands (`REQ-TRN-012`, `REQ-TRN-013`, `REQ-TRN-016`, `REQ-TRN-017`) | A bounded per-session inbox, dropped with the session | Core request on the command subject; no stream may capture it |
| Heartbeat and offset (`REQ-TRN-014`, `REQ-TRN-015`) | Heartbeats still run, so a stuck edge role is detected; the offset is zero | Heartbeats measure a real offset |
| Versions (`REQ-TRN-006`, `REQ-TRN-007`) | One binary, so versions are equal; negotiation still runs | Edges and server may differ by one version |

Guarantees that exist only where the roles are separate processes do not
apply in-process, and are not claimed for it: a server that restarts while
its edges keep running and catches up from a stream (in-process, a restart
restarts both roles and the edge buffer replays), plugins subscribing to
data without the edge knowing ([extensions.md](extensions.md)), and broker
credentials and TLS ([read-write-separation.md](read-write-separation.md),
plant mode).

### NATS JetStream (plant mode)

| Message kind | Subject | Mechanism |
|---|---|---|
| Sample | `data.<site>.<tag path>` | JetStream stream |
| Alarm event | `alarm.<site>.<tag path>.<alarm>` | JetStream stream |
| Gap marker, hello, heartbeat | `edge.<site>.<edge id>.<kind>` | JetStream (gap) · core request–reply (hello, heartbeat) |
| Command | `cmd.<site>.<command path>` | **Core NATS only** — no stream may capture `cmd.>` |
| Command result | `result.<site>.<command path>` | JetStream stream |

- The five roots are disjoint; no subject belongs to two.
- Wildcards follow the plant hierarchy: `data.<site>.zone_1.>` is all of
  zone 1.
- Per-identity subject permissions are specified in
  [security.md](security.md).
- JetStream adds what the buffer alone does not: the server can restart and
  catch up from the stream, and plugins can subscribe without the edge
  knowing about them ([extensions.md](extensions.md)).

This binding is specified, not built.

A direct edge-to-server binding with no broker is possible under this
contract and is *deferred* with its trigger in
[business/deferred.md](../business/deferred.md).

## Encoding and versioning

- Message types are defined once, in `iron-domain`. The v1 encoding, for
  bindings that cross a process boundary, is JSON with schemas generated
  from those types — chosen so a human can read a subject with standard
  tools. A binary encoding is adopted only if the scaling benchmark
  ([architecture.md](architecture.md)) shows encoding to be the bottleneck.
- The protocol version is a single integer in the hello. A server MUST
  support the current version and the previous one, so edges and servers
  can be upgraded one at a time. `REQ-TRN-007 integration`
- The upgrade order is server first, then edges: an edge newer than its
  server is a version the server does not support, and the session fails
  as above. The session runs at the version the edge offered.
