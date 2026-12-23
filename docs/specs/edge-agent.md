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
  a value is `GOOD`, or `UNCERTAIN` when the device marks it so; a timeout is `UNCERTAIN`, and `BAD` from the third
  consecutive one; a protocol exception or refusal, an undecodable answer,
  a silent device behind a broker, or an unreachable device is `BAD` at once,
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
  so a plant that loses its server does not lose its alarms. `REQ-EDG-007 unit pending`
- An agent MAY be started knowing which of its alarms the server's journal
  holds active; in the single-process role it always is. Detection of
  each such alarm MUST then start active, so a restart or a configuration
  reload sends no new ACTIVE for a condition that still holds, and sends
  RTN for one that no longer does. `REQ-EDG-034 unit`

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
  `(tag, timestamp)`; consumers MUST deduplicate on it. `REQ-EDG-009 unit untested`
- A message leaves the buffer only when the transport has acknowledged it,
  and replaying a backlog MUST NOT delay current samples or alarm events
  ([transport.md](transport.md)). `REQ-EDG-010 unit`
- The agent MUST hand a message produced now to the current session on the
  live lane. A message it could not hand over then — no session, or the live
  lane full — and every message a session was handed but did not
  acknowledge before it ended, stays in the buffer in the order it was
  produced and is sent later on the replay lane, oldest first, with
  whatever capacity the live lane leaves (`REQ-TRN-005`, `REQ-TRN-009`). `REQ-EDG-020 integration`
- The buffer MUST survive a restart of the agent — a deploy, a crash, a
  power cut: what was not acknowledged when it stopped is replayed by the
  next run, within the durability window of
  [Persistence](#persistence). `REQ-EDG-021 integration`

### Persistence

The buffer lives in memory, where its policy runs, and is mirrored to a
**store** on disk: a SQLite database
([ADR 0020](../decisions/0020-persistent-edge-buffer.md)) at
`IRON_BUFFER_PATH`, by default `buffer.db` in the data directory
([deployment.md](deployment.md#environment-variables)). An agent given no
store path keeps a memory-only buffer and loses it on restart; that is for
tests, never a deployment. The store is a mirror, not a second policy: what
it holds is always a state the memory buffer was in.

- The store MUST hold every message the buffer holds, waiting or in flight,
  with every field it was produced with, so it keeps its identity
  ([transport.md](transport.md#identity)), and the pending gap marker.
  `buffer.dropped` and `link.refused` count since the agent started and are
  not stored. `REQ-EDG-029 integration`
- The agent MUST write changes to the store in batches: at most one commit
  in progress, started once per **sync interval** (a setting of the agent,
  default 1s), each commit one transaction that is durable when it returns
  (SQLite WAL with `synchronous=FULL`, as for the historian,
  `REQ-HIS-007`). A commit records its **covered time**, up
  to which every reading the agent took is in the store. A reading carries the
  time it was taken and reaches the agent a moment later, so a commit MUST NOT
  vouch for the second before its batch was cut. One exception: a source that
  stamps a value up to one `scan_rate` back, as OPC UA does, can lose such a
  value before the gap when its `scan_rate` is longer than a second. A message is durable only once a commit containing it has
  returned; the agent never reports more. Acquisition MUST NOT wait for the
  store: a commit runs off the acquisition loop, the changes made meanwhile
  go into the next one, and a failed commit is merged into the next one. `REQ-EDG-030 integration`
- The **durability window** follows: a power cut loses at most the messages
  produced after the last commit that returned was cut — one
  sync interval and the commit's own duration while the disk keeps up. The gap
  reported for it starts one second earlier, and samples stored inside a gap
  stay visible ([historian.md](historian.md#the-value-in-force)). A
  message produced and acknowledged within one interval never reaches the
  disk, which is what keeps a healthy link from writing every sample. A
  disk slower than the interval makes commits rarer and larger, never
  blocks acquisition and never discards more than the overflow rules do;
  the window grows instead, and `_iron.<edge id>.buffer.persistent` turns
  `false` while the last batch that was committed is more than three intervals old.
- On start, the agent MUST load the store before it acquires anything: every
  stored message is waiting again — one that was in flight included — in
  the order it was produced, with its original fields, so a message the
  server had already accepted arrives as a duplicate it recognises
  (`REQ-TRN-003`); a gap marker that was in flight becomes pending again,
  merged as at a session's end; a store holding more messages than the
  buffer's capacity is cut down by the overflow rules below. `REQ-EDG-031 integration`
- On start, when the store has a covered time, the agent MUST cover its own
  downtime with a gap marker: from one millisecond after the covered time
  to its clock at start, for every area it owns, merged into the pending
  marker, with `alarm_events_lost` set unless the previous run stopped
  cleanly. The marker covers both the time no agent ran and whatever a power
  cut lost inside the window, so the historian shows the outage as a gap
  rather than a value held across it
  ([historian.md](historian.md#the-value-in-force)). The recovered buffer
  and the marker are committed before acquisition starts. A clean stop is a
  requested one: the agent takes in the readings that still arrive while the
  commit in progress ends, and for at least 100 ms, then commits once more. That
  commit records the stop and covers the time up to the request. Opening the store clears
  that record in the same transaction that reads it, so a run that fails
  to write anything afterwards still counts as unclean. `REQ-EDG-032 integration`
- A store the agent cannot read — not a SQLite database, failing SQLite's
  `quick_check`, holding a message it cannot decode, or written by a newer
  schema than the agent knows, as after a downgrade of the binary — MUST
  NOT stop acquisition: the agent moves the file, and its WAL, aside to
  `<path>.quarantined-<UTC ms>`, never deletes or writes it, starts an
  empty store, publishes `_iron.<edge id>.buffer.quarantined` as `true` for
  that run, and reports the quarantined path to whoever started it. It sends no downtime marker, because the time the
  lost store covered is unknown; the in-force period of `REQ-HIS-009`
  bounds what the lost messages leave behind. A store that cannot be opened
  for any other reason (permissions, a missing directory, a full disk,
  another process holding it) is left as it is, and the agent runs with a
  memory-only buffer, publishes `_iron.<edge id>.buffer.unavailable` as
  `true`, and reports the error to whoever started it, so a store that was
  configured and failed is never mistaken for one that was not
  configured. A store lost during the run is reported the same way. `REQ-EDG-033 integration`

The agent holds the lock of `<path>.lock` while the store is open, so two
agents cannot share one file, while `iron backup` can read it. Restore and backup of the store follow
[operations.md](operations.md#backup-and-restore); write volume and storage
wear are in [deployment.md](deployment.md#storage-wear).

### Overflow

The buffer is bounded by a count of messages, a setting of the agent
(default 100 000); the store mirrors the buffer, so the same bound holds
on disk. A message is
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
| `_iron.<edge id>.buffer.persistent` | bool | The buffer has a store, its last commit succeeded, and the batch it committed last is at most three sync intervals old |
| `_iron.<edge id>.buffer.quarantined` | bool | The agent found its store unreadable at start and quarantined it |
| `_iron.<edge id>.buffer.unavailable` | bool | A store is configured but could not be opened, or was lost during the run; the buffer is memory-only |
| `_iron.<edge id>.link.refused` | uint32 | Messages the transport refused as outside the edge's areas since agent start |
| `_iron.<edge id>.link.areas_match` | bool | The areas the transport assigns the edge are the areas it acquires |
| `_iron.<edge id>.clock.trusted` | bool | The clock has been synchronized by NTP or set from an RTC in this run ([Time](#time)) |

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
   in [command-path.md](command-path.md) (`REQ-CMD-007`, `REQ-CMD-008`,
   `REQ-CMD-016`)

Commands to one device are written one at a time, in the order they came,
also when `config/connections.yaml` gives the device two names. The device
is recognised by its protocol and address as text, without regard to case;
a host name and an IP address of one device, two paths of one serial port
(a symlink), or two units one device answers to are taken for two, and their commands are not kept in order. A command
MUST NOT wait for the write of a command to another device, and neither may the feedback of a command already written: a
device that does not answer holds back only its own commands. A `false`
of a bool command supersedes each `true` of that command still waiting: the
`true` is never sent and ends `FAILED` with reason `superseded`, and the `false`
waits at the end of the queue. Nothing else is dropped, and nothing overtakes. `REQ-EDG-036 integration`

A result the edge cannot hand over because its session has ended is kept
and sent on the next session, up to 1024 of them, so a result buffered
across a disconnect still reaches the Command Service as a correction
(`REQ-CMD-010`). The executor is `iron-edge`'s `executor` module, started
in every run; outside simulation it holds the drivers' write handles
([security.md](security.md#who-acts)).

The envelope, the delivery rules, and the full lifecycle are specified in
[command-path.md](command-path.md).

## Extending the agent

Simple computed values are derived tags and need no code
([tag-model.md](tag-model.md)). A custom driver or heavier logic is a separate
program that serves its values over an open protocol
([extensions.md](extensions.md#a-protocol)).

## Time

- The agent assigns timestamps at acquisition, in UTC.
- The agent maintains an estimate of its clock offset from the server over
  the transport session; command TTLs are checked against it
  ([transport.md](transport.md)).
- The agent SHOULD sync via NTP. A board without a battery-backed RTC
  boots with a wrong clock until NTP syncs, so the clock is **trusted**
  only once the operating system has reported it synchronized by NTP or
  set from a hardware RTC at boot, at least once in this run (how it is
  checked: [deployment.md](deployment.md#the-clock)). Until then the agent
  MUST mark every sample it publishes, system tags included,
  `clock_suspect`, and publish `clock.trusted` as `false`; where the check
  cannot run, nothing is marked for this reason and `clock.trusted` is not
  published. `REQ-EDG-012 unit`
- Per alarm, the agent MUST stamp each transition later than the
  alarm's previous one — one millisecond after it when the clock reads
  no later, as for two transitions in one scan — starting from the time the server's journal holds for the
  alarm's condition when it is started knowing it (`REQ-EDG-034`), so a
  clock stepped back, within a run or across a restart, never makes an
  alarm event late in the journal (`REQ-ALM-011`) and its condition
  stuck. `REQ-EDG-035 unit`
- A clock stepped back is otherwise handled per tag (`REQ-EDG-018`,
  `REQ-EDG-025`); a clock stepped forward — NTP correcting a board that
  booted behind — leaves a stretch in which nothing was published, which
  the historian shows as values that lapsed (`REQ-HIS-009`), never as a
  value held across it.
- Where the protocol provides device timestamps (OPC-UA), they decide a
  sample's age, never its clock (`REQ-DRV-042`); the device's own
  timestamp is not stored.
