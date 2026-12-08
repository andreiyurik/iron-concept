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

When the network goes down, the agent writes samples and alarm events to a
local SQLite buffer. When the network returns, it replays in order.

- Replayed samples carry their original acquisition timestamps; the historian
  MUST accept out-of-order inserts ([historian.md](historian.md)). `REQ-EDG-008 unit`
- Buffer size is bounded by disk watermark; on overflow the agent drops the
  oldest *samples* first and alarm events last, and records a gap marker so
  the historian shows a documented gap instead of silently missing data.
- Delivery is at-least-once, so duplicates are possible. Sample identity is
  `(tag, timestamp)`; consumers MUST deduplicate on it. `REQ-EDG-009 unit`
- A message leaves the buffer only when the transport has acknowledged it,
  and replaying a backlog MUST NOT delay current samples or alarm events
  ([transport.md](transport.md)). `REQ-EDG-010 unit`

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

## Command execution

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
