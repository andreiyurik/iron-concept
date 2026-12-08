---
status: draft
type: spec
depends-on: [tag-model, alarm-engine, read-write-separation, protocol-drivers, transport]
---

# Edge Agent (iron-edge)

The runtime layer. Runs on the factory floor — on the same DIN-rail hardware as
the PLC, on a Raspberry Pi in the cabinet, or on an x86 mini-PC. It is not a
relay. Everything between the wire and the message broker is its responsibility.

The choice of Rust for this component is a safety requirement, not a
preference: [decisions/0001-rust-for-edge.md](../decisions/0001-rust-for-edge.md).

## Responsibilities

1. Poll field devices according to `config/tags/` — connections, addressing,
   poll grouping, and per-device supervision are specified in
   [protocol-drivers.md](protocol-drivers.md)
2. Convert raw values to engineering units, assign quality and timestamp
3. Evaluate the derived tags whose inputs it owns ([tag-model.md](tag-model.md))
4. Filter by deadband, send samples to the server ([transport.md](transport.md))
5. **Evaluate first-level alarms locally** (see below)
6. Buffer everything when the network is down; replay when it returns
7. Execute authorized commands addressed to it
8. Serve a local read-only fallback page for operators

The agent runs as its own process next to the PLC in plant mode, and as a
role inside the single `iron` process in the default deployment
([deployment.md](deployment.md)). Everything below holds in both.

## Acquisition pipeline

Every per-point outcome a driver reports
([protocol-drivers.md](protocol-drivers.md#the-driver-contract)) passes the
same steps, whatever the driver. Each step's rule lives where it is linked;
this section fixes their order and what no other spec pins.

1. **Timestamp** — the agent's clock when the response arrived, one for
   every outcome of that response (`REQ-DRV-011`); a simulator sample is
   stamped at `k · scan_rate` after the simulator started (`REQ-DRV-015`)
2. **Acquisition quality** from the outcome ([Data quality](#data-quality))
3. **Value** — decoded from the device, or the simulator's held value
   (`REQ-DRV-017`)
4. **Scaling and range quality** ([tag-model.md](tag-model.md#scaling))
5. **Alarm detection** ([First-level alarm evaluation](#first-level-alarm-evaluation))
6. **Derived tags** that read the tag
7. **Publish filter** ([Deadband filtering](#deadband-filtering))
8. **Send, or buffer** ([Store-and-forward buffer](#store-and-forward-buffer))

Normative behavior:

- The agent MUST apply these steps in this order to every outcome, so that
  alarm detection and derived tags see every result before deadband, and a
  published sample carries exactly the value, quality, and timestamp alarm
  detection saw. The quality of a result is the worse of its acquisition
  quality and its range quality. `REQ-EDG-014 unit`
- A result whose acquisition quality is `UNCERTAIN` (a missed scan) MUST
  carry the last value the tag acquired, as it was converted then, and a
  result whose acquisition quality is `BAD` MUST carry no value; a tag that
  has never acquired a value carries none. `REQ-EDG-015 unit`
- The outcomes of one driver response, or the simulator samples taken at
  one instant, whatever their scan rates, form a **batch**. After every outcome of a
  batch has passed alarm detection, the agent MUST evaluate each derived
  tag that one of the batch's tags feeds, directly or through another
  derived tag, exactly once, in dependency order (`REQ-EXP-003`), from the
  current pre-deadband results of its inputs. The result carries the
  batch's timestamp and the quality of `REQ-EXP-007`; an input with no
  result yet counts as `BAD`; a computation with no value is `BAD` with no
  value (`REQ-EXP-006`); a value outside the derived tag's `range` is
  `UNCERTAIN`, as for a tag without scaling (`REQ-TAG-012`). The derived
  result then passes alarm detection and the publish filter like any tag. `REQ-EDG-016 unit`
- The agent MUST evaluate a derived tag exactly when it owns the tag's area
  and acquires or evaluates every tag the expression references; the
  server evaluates every other derived tag
  ([tag-model.md](tag-model.md#derived-tags)), because an edge may publish
  only into the areas it owns ([transport.md](transport.md#addresses)). `REQ-EDG-017 unit`
- Per tag, published timestamps MUST strictly increase, and a change of
  value or quality is never held back. A result whose timestamp is not
  later than the tag's last published sample — two results within one
  millisecond, or a wall clock stepped back — publishes only if it changes
  value or quality or crosses an alarm limit, and is then stamped one
  millisecond after the last published sample and marked `clock_suspect`;
  a heartbeat is due only once the timestamp has passed the last published
  one. `REQ-EDG-018 unit`
- The agent MUST detect a wall clock that stepped back: from the moment the
  clock reads earlier than the latest time it has read before, until it
  reads later than that time again, every sample it publishes, system tags
  included, is marked `clock_suspect` ([Time](#time)). `REQ-EDG-025 unit`

Pipeline cases are pinned in [`conformance/edge.yaml`](../../conformance/edge.yaml).

## Deadband filtering

A temperature sitting at 87.3°C ± 0.05°C generates no traffic at
deadband = 0.5°C. For typical analog tags most polls should produce no publish — 80–90% is the
design expectation, not a measurement.
Digital tags publish only on change.

Normative behavior:

- The agent MUST publish when `|current − last_published| >= deadband`. `REQ-EDG-001 unit`
- The agent MUST publish on any quality change, regardless of deadband. `REQ-EDG-002 unit`
- The agent MUST publish when the value crosses any alarm limit defined for
  the tag, regardless of deadband. A value creeping from 179.8 to 180.2 in
  0.3-steps with deadband 0.5 still crosses the HIGH limit at 180.0 — the
  crossing publishes immediately. **Deadband must never delay or mask an alarm.** `REQ-EDG-003 unit`
- The agent MUST publish a heartbeat sample at a configurable maximum interval
  (default 60s) even when nothing changed, so downstream consumers can
  distinguish "stable value" from "dead link". `REQ-EDG-004 unit`
- A value equal to the last published one MUST NOT publish on deadband
  grounds: with `deadband: 0` any change publishes and a repeat does not. A
  `bool` tag publishes when its value changes; `deadband` does not apply to
  it. A result without a value differs from one with a value. `REQ-EDG-019 unit`

The heartbeat interval is a setting of the agent, not a field of a tag. It
is measured from the tag's last published sample, and the heartbeat is the
result that found it due — its value, quality, and acquisition timestamp —
so a tag that stops producing results also stops heartbeating, which is
what tells a consumer the link or the device is gone. Publish sequences are
pinned in [`conformance/publish.yaml`](../../conformance/publish.yaml).

```rust
// The filter knows about quality and alarm limits — not just the delta
pub fn should_publish(&self, current: Sample) -> bool {
    let value_moved   = (current.value - self.last_published.value).abs() >= self.deadband;
    let quality_moved = current.quality != self.last_published.quality;
    let limit_crossed = self.alarm_limits.iter()
        .any(|l| l.crossed_between(self.last_published.value, current.value));
    let heartbeat_due = self.since_last_publish() >= self.max_publish_interval;
    value_moved || quality_moved || limit_crossed || heartbeat_due
}
```

## Data quality

Every sample carries `GOOD / UNCERTAIN / BAD`. Downstream consumers never guess
whether the sensor is alive.

| Transition | Trigger |
|---|---|
| → `UNCERTAIN` | Raw value out of declared raw range (broken wire, sensor fault); stale data (1 missed scan) |
| → `BAD` | Read timeout (3 consecutive missed scans, configurable); protocol exception; device unreachable |
| → `GOOD` | Successful read with in-range raw value |

Quality transitions always publish (deadband does not apply).

- The agent MUST derive a point's acquisition quality from the driver's
  per-point outcomes ([protocol-drivers.md](protocol-drivers.md#the-driver-contract)):
  a value is `GOOD`; a timeout is `UNCERTAIN`, and `BAD` from the third
  consecutive one; a protocol exception, an undecodable answer, or an
  unreachable device is `BAD` at once,
  and a timeout after any of them stays `BAD` until a value arrives. Range
  quality from scaling then applies on top. Sequences are pinned in
  [`conformance/polling.yaml`](../../conformance/polling.yaml). `REQ-EDG-013 unit`

## First-level alarm evaluation

The agent — not the server — evaluates alarm limits, because the agent is the
component guaranteed to be alive next to the process:

- The agent MUST evaluate every alarm limit defined in `config/tags/` on every
  scan, before deadband filtering. `REQ-EDG-005 unit`
- Alarm state transitions (ACTIVE / RTN) MUST be sent as discrete alarm
  events — a message kind of their own, not a field on a sample
  ([transport.md](transport.md)) — buffered with the same durability as
  samples. `REQ-EDG-006 unit`
- During a network outage the agent MUST continue evaluating alarms and MUST
  be able to deliver critical notifications through a configurable local
  channel (GSM modem, local relay/sounder output, SMTP on the OT network) —
  so a plant that loses its server does not lose its alarms. `REQ-EDG-007 unit`

What the agent does **not** do: acknowledgment, escalation, shelving,
notification routing — that is server-side aggregation. The split is specified
in [alarm-engine.md](alarm-engine.md). And the agent never *acts* on an alarm:
automatic protective reactions belong in the PLC.

## Store-and-forward buffer

Every sample, alarm event, and gap marker enters a local buffer when it is
produced and leaves it only when the transport has acknowledged it
(`REQ-TRN-008`). When the network goes down the buffer fills; when it
returns, the agent replays it.

- Replayed samples carry their original acquisition timestamps; the historian
  MUST accept out-of-order inserts ([historian.md](historian.md)). `REQ-EDG-008 unit`
- Delivery is at-least-once, so duplicates are possible. Sample identity is
  `(tag, timestamp)`; consumers MUST deduplicate on it. `REQ-EDG-009 unit`
- A message leaves the buffer only when the transport has acknowledged it,
  and replaying a backlog MUST NOT delay current samples or alarm events
  ([transport.md](transport.md)). `REQ-EDG-010 unit`
- The agent MUST hand a message produced now to the current session on the
  live lane. A message it could not hand over then — no session, or the live
  lane full — and every message a session was handed but did not
  acknowledge before it ended, stays in the buffer in the order it was
  produced and is sent later on the replay lane, oldest first, with
  whatever capacity the live lane leaves (`REQ-TRN-005`, `REQ-TRN-009`). `REQ-EDG-020 integration`
- The buffer MUST survive a restart of the agent: what was not acknowledged
  when it stopped is replayed by the next run. The default deployment keeps
  it in SQLite next to the server's data, plant mode at `IRON_BUFFER_PATH`
  ([deployment.md](deployment.md#environment-variables)). `REQ-EDG-021 integration`

### Overflow

The buffer is bounded — by a disk watermark when it is on disk, by a count
of messages otherwise; both are settings of the agent. A message is
**waiting** while it has not been handed to the current session; a message
handed over and not yet acknowledged is **in flight**.

- When a message is added to a full buffer, the agent MUST discard one
  waiting message, the new one included as a candidate: the oldest waiting
  sample if there is one, otherwise the oldest waiting alarm event. A
  message in flight is never discarded, and neither is a gap marker; when
  nothing is waiting but the new message, the new message is discarded. `REQ-EDG-022 unit`
- Every discarded sample or alarm event of an owned area MUST be covered by
  a gap marker ([transport.md](transport.md#fields)): the agent keeps one
  pending marker that grows to cover the area and timestamp of each
  discarded message, with `alarm_events_lost` set once an alarm event was
  discarded. The pending marker does not count against the bound, and it is
  sent before any other waiting message as soon as there is a session; a
  loss after it was sent starts a new one. A marker whose session ended
  before it was acknowledged becomes pending again, merged with any newer
  loss. `REQ-EDG-023 unit`
- A discarded sample of a system tag (`_iron.<edge id>.…`) is counted in
  `_iron.<edge id>.buffer.dropped` and not covered by a marker, because a
  marker names only areas the edge owns.
- A message the transport refuses as outside the edge's areas
  (`REQ-TRN-011`) is a configuration fault, not a loss. The agent MUST drop
  it at once, never send it again, neither cover it by a gap marker nor
  count it in `buffer.dropped`, and count it in
  `_iron.<edge id>.link.refused`. A gap marker never names an area the
  transport has not assigned the edge, once a session has told it which
  areas those are: a refused marker loses only the areas it does not own and
  is sent again with the rest, and is dropped only when no owned area is
  left. When a session opens, the agent MUST compare the areas the transport
  assigns it with the areas it acquires and publish the result as
  `_iron.<edge id>.link.areas_match`. `REQ-EDG-028 integration`

Overflow cases are pinned in [`conformance/edge.yaml`](../../conformance/edge.yaml).

## Autonomous operation

The factory floor keeps working when the server is unreachable:

- Polling continues, buffering continues, local alarm evaluation continues.
- The agent serves a **local read-only fallback page** (plain HTML over HTTP on
  the OT network): current values, qualities, and active alarms for its tags.
  When iron-server is down, the operator is degraded — not blind. This page is
  READ-only by construction: the fallback server has no code path to the
  command executor.
- Command execution requires the server (commands originate only from the
  Command Service). Loss of server means loss of *remote* control — local
  control at the PLC/panel level is unaffected, which is exactly the
  degradation order a plant expects.

## System tags

Besides those of its connections
([protocol-drivers.md](protocol-drivers.md#system-tags)), the agent
publishes its own health in the reserved `_iron` area:

| Tag | Type | Meaning |
|---|---|---|
| `_iron.<edge id>.link.online` | bool | The agent has a live transport session |
| `_iron.<edge id>.buffer.pending` | uint32 | Messages in the buffer, waiting or in flight |
| `_iron.<edge id>.buffer.dropped` | uint32 | Messages discarded on overflow since agent start |
| `_iron.<edge id>.link.refused` | uint32 | Messages the transport refused as outside the edge's areas since agent start |
| `_iron.<edge id>.link.areas_match` | bool | The areas the transport assigns the edge are the areas it acquires |

`link.online` turns `false` within one transport heartbeat interval
([transport.md](transport.md#session)) of the session's end: the agent
learns of the end at its next heartbeat or send.

- The agent MUST sample its system tags, and those of its connections,
  once per second, stamped with that time and with quality `GOOD`. They
  pass the publish filter like any `bool` or numeric tag with `deadband: 0`. `REQ-EDG-024 integration`

- The agent MUST refuse to start when a tag of an area it owns has a source
  no driver of the agent acquires, naming the tag and the source, rather
  than leave the tag silently unread. `REQ-EDG-026 unit`

## Command execution

- The acquisition loop MUST NOT hold a session's command handle
  ([ADR 0015](../decisions/0015-transport-crate-and-capability-handles.md)):
  it hands the handle of each session to the command executor, or drops it
  when there is none, so the transport reports the command side closed. `REQ-EDG-027 integration`

The command executor is a distinct module that alone holds the drivers'
write handles and accepts input only from the Command Service
([read-write-separation.md](read-write-separation.md)). For each received
command it MUST: `REQ-EDG-011 unit`

1. Reject a duplicate `id`, an expired TTL, or a `config_hash` that differs
   from its own
2. Validate the command against its own `config/commands/` (unknown command
   → reject)
3. Send `DELIVERED` on acceptance, before the write
4. Execute the protocol write, ahead of pending reads on that connection; a
   write to a connection that is down fails at once (`FAILED`) and never
   waits for a reconnect; a write that times out or is cut off mid-request
   is `FAILED` with reason `outcome_unknown`, because it may have executed
   ([command-path.md](command-path.md#execution))
5. Read back the target where the protocol allows, and send a result with
   the observed value
6. When the command declares a `feedback_tag`, watch that tag and report
   `CONFIRMED` or `FAILED` (feedback timeout) — the final state rules are
   in [command-path.md](command-path.md) (`REQ-CMD-007`, `REQ-CMD-008`)

The envelope, the delivery rules, and the full lifecycle are specified in
[command-path.md](command-path.md).

## Extending the agent

Simple computed values are derived tags and need no code
([tag-model.md](tag-model.md)). Custom protocol drivers and heavier logic
are plugins — separate programs with their own credentials
([extensions.md](extensions.md)). In-process WASM modules on the edge are
*deferred* ([business/deferred.md](../business/deferred.md)).

## Time

- The agent assigns timestamps at acquisition, in UTC.
- The agent maintains an estimate of its clock offset from the server over
  the transport session; command TTLs are checked against it
  ([transport.md](transport.md)).
- The agent SHOULD sync via NTP; on hardware with no reliable clock it MUST
  mark samples so the historian can flag suspect timestamps. `REQ-EDG-012 unit`
- Where the protocol provides device timestamps (OPC-UA), both device and
  agent timestamps are preserved.
