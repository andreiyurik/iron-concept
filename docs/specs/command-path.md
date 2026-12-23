---
status: draft
type: spec
depends-on: [read-write-separation, security, edge-agent, transport, config-lifecycle]
---

# Command Path (WRITE)

Every change IRON makes to the physical world goes through exactly one pipeline.
There is no second way to write.

```
Operator (UI / API), or a rule (the automatic operator)
  → Authentication
  → Role check (the site-wide role, security.md)
  → Confirmation (when required)
  → Command Service
  → Audit journal (local, append-only, fsync)        ← gate
  → Transport: command to the owning edge (at-most-once, never stored)
  → Edge agent: check id · TTL · config hash → validate against
    config/commands/ → protocol write → read-back
  → Result event (ACK / NACK) → audit record completed → UI feedback
```

Requests enter through one authenticated endpoint of the Command Service
API. The real-time WebSocket cannot carry a command
([read-write-separation.md](read-write-separation.md)).

## Command definition

```yaml
# config/commands/reactor_01.yaml — physically separate from tags/
reactor_01:
  pump_start:
    target: modbus://plc_01/coil/0x0020
    type: bool
    requires_role: operator
    requires_confirm: true     # refused unless the request says it was confirmed
    cooldown: 10s              # at most one start per 10s; it never holds back a stop
    feedback_tag: pump_01.running   # expected state confirmation
    feedback_timeout: 5s
  setpoint_temperature:
    target: modbus://plc_01/holding/0x2000
    type: float32
    requires_role: operator
    limits: [20, 150]          # server rejects values outside; PLC enforces its own limits too
    max_step: 10               # reject changes larger than 10°C from the feedback at once
    feedback_tag: reactor_01.temperature_setpoint
    feedback_timeout: 5s
```

| Field | Meaning |
|---|---|
| `target` | Writable address: a Modbus coil or whole holding register value, an S7 address, an OPC UA node, or an MQTT topic — [protocol-drivers.md](protocol-drivers.md#writes) |
| `type` | The value's type, as for a tag; required |
| `requires_role` | Minimum role, default `operator`, never `viewer` ([security.md](security.md#roles)) |
| `requires_confirm` | The Command Service refuses a request that was not confirmed, and no rule may send the command (`IRON-E057`); default `false`. IRON's own screens ask before every command either way ([visual-system.md](visual-system.md#custom-dashboards)) |
| `cooldown` | Minimum interval between issues of this command; for a bool command between issues of `true`, and `false` is never held back ([below](#a-stop-is-never-held-back)); none by default |
| `limits` | Server-side bounds `[low, high]` for a numeric write |
| `max_step` | Largest change from the feedback tag's current value; needs `feedback_tag` |
| `feedback_tag` / `feedback_timeout` | Tag that must reflect the new state, and how long it may take (default 10s); timeout produces a FAILED result |
| `feedback_tolerance` | How close a numeric feedback value must come to the written value; default 1 % of the `limits` span, exact without `limits` |
| `evidence` | Which document a fact comes from — [config-lifecycle.md](config-lifecycle.md#evidence-where-a-fact-comes-from) |

`iron validate` MUST reject a command definition the Command Service could
not carry out as written, each with a code, the file and line, and a hint:
a target that no driver writes or that is one bit of a register
(`IRON-E051`); `max_step` or `feedback_tolerance` without `feedback_tag`, a
feedback tag whose type is bool where the command writes a number or the
reverse, a zero `feedback_timeout`, and a command whose TTL, grace window,
and `feedback_timeout` add up to more than the result retention of 10
minutes ([transport.md](transport.md)) (`IRON-E052`); `limits`, `max_step`,
or `feedback_tolerance` on a bool command, and limits the command's type
cannot hold exactly (`IRON-E053`); a numeric command whose feedback tag has
a `scaling`, or a `unit` other than the command's, since nothing converts
between them (`IRON-E054`). The choices behind these rules are in
[ADR 0031](../decisions/0031-the-first-write-path.md). `REQ-CMD-012 unit`

## The command envelope

What the Command Service sends to the edge, for every command:

| Field | Meaning |
|---|---|
| `id` | Unique identifier assigned by the Command Service; the key of the audit record |
| `command` | Canonical path of the command definition (`reactor_01.pump_start`) |
| `value` | The value to write, already validated against `type`, `limits`, `max_step` |
| `issued_at` | Server time at which the journal entry was written |
| `ttl` | How long the command stays valid (default 10s) |
| `config_hash` | The effective-config hash the server validated against ([config-lifecycle.md](config-lifecycle.md)) |
| `issuer` | Operator identity and role, for the edge's own log |
| `awaits_feedback` | `true` when the definition declares a `feedback_tag`, so `EXECUTED` is not the last state |

## Command lifecycle

Every command is a tracked state machine, not a fire-and-forget write:

```
ISSUED → DELIVERED (edge accepted) → EXECUTED (protocol write OK)
       → CONFIRMED (feedback_tag reached expected state)
       | REJECTED (edge refused: unknown command, config mismatch, duplicate id)
       | FAILED (protocol exception / read-back mismatch / feedback timeout)
       | EXPIRED (not accepted within TTL — edge offline or too late)
```

Every state transition is appended to the audit record, and the UI shows the
lifecycle explicitly — an operator always knows whether the command was
confirmed, failed, rejected, or expired.

Every command handed to an edge MUST end in exactly one final state.
`REJECTED`, `FAILED`, and `EXPIRED` are always final. `CONFIRMED` is final
and exists only for a command with a `feedback_tag`. `EXECUTED` is final for
a command without a `feedback_tag` — it means the write succeeded and, where
the protocol allows, read back as written; it never claims a confirmation
that was not asked for. For a command with a `feedback_tag`, `EXECUTED` is
an intermediate state, followed by `CONFIRMED` or `FAILED`; it may carry
`readback_failed` — the device, or an MQTT broker on its behalf, acknowledged the write but it was not read
back — so only `CONFIRMED` proves the state, and a command whose feedback
then times out ends `FAILED` with `readback_failed`, an unknown outcome,
because the write may or may not have taken effect. The envelope's
`awaits_feedback` tells every party which case applies. `REQ-CMD-008 integration`

The Command Service never reports that a write did not happen when it
may have. Results travel at-least-once and an edge buffers them across a
disconnect, so a missing result proves nothing; only an authoritative
source can say a command was not executed. The Command Service MUST
apply these rules: `REQ-CMD-009 integration`

- `EXPIRED` is recorded only from an authoritative source: the transport
  refusing the command synchronously at issue (no live session, busy, TTL
  already passed — [transport.md](transport.md)); the transport's `EXPIRED`
  for a command handed over but never received by the edge; or the edge's
  own `EXPIRED` (too late, or no clock estimate). The Command Service's
  own deadline never produces `EXPIRED`.
- Once the transport has handed a command over and no authoritative
  `EXPIRED` has come, a command with no final state by its deadline —
  `issued_at + ttl + grace`, plus `feedback_timeout` when it awaits
  feedback — becomes `FAILED` with reason `outcome_unknown`, whether or
  not `DELIVERED` arrived: **the write may or may not have happened**. The
  journal and the UI show it as unknown, never as "did not happen", and
  the operator checks the process before issuing it again.
- The **grace window** only decides when the operator sees "unknown". It
  is three heartbeat intervals plus `(3 + 3 × retries) × timeout` of the
  target's connection. The basis: a session with no heartbeat for three
  intervals is dead ([transport.md](transport.md)), so three intervals
  bound the round trip that set the edge's clock-offset estimate (whose
  error is at most half of it) and the time a result spends in transit on
  a live session. Waiting for the request slot is inside the TTL, which
  holds until the write is sent; the write is then sent once and its
  read-back up to `1 + retries` times, each bounded by `timeout`
  ([protocol-drivers.md](protocol-drivers.md), Supervision), so the device
  takes at most `(2 + retries) × timeout`. The rest is a margin for a shared
  serial line, where the read-back also waits for other units; if many of
  them are silent at once it may not be enough, and the late result arrives
  as a correction. Reconnect backoff is not covered, because a write to a
  connection that is down fails at once ([edge-agent.md](edge-agent.md),
  Command execution).
- It keeps the first final state per command id; that is the state
  machine's outcome.

A result from the edge that arrives after the Command Service finalized a
command as `outcome_unknown` MUST be appended to the audit record as a
**correction** that resolves the unknown outcome, and shown beside it in
the UI and in the API's `attention` list. The same holds for any edge
result that contradicts an authoritative `EXPIRED` — which would mean a
binding or edge defect. A second final state the edge reports after its
first is refused back to the edge by the binding (`REQ-TRN-017`) and is written
to the edge's process log; one that reaches the Command Service anyway — after a
restart, or through a binding without that check — is journaled as
ignored. Nothing is silently dropped. `REQ-CMD-010 integration`

A correction MUST also raise a system alarm naming the command: alarm
`correction` on the system tag `_iron.server.commands.<command path>`,
priority 1, raised and returned at once so that it stands unacknowledged
until an operator acknowledges it. The alarm is a notification; like every
alarm it never acts ([read-write-separation.md](read-write-separation.md)). `REQ-CMD-018 integration`

### Delivery: at most once, never late

Stale and repeated commands are the most dangerous kind. Four rules remove
them:

- **No storage, no retry.** The transport MUST deliver a command at most
  once and MUST NOT store it ([transport.md](transport.md)). If the owning edge has
  no live session, the command goes straight to `EXPIRED`. Nothing waits in
  a queue for the link to return. The Command Service never re-sends; an
  operator who wants to try again issues a new command with a new `id`. `REQ-CMD-004 integration`
- **The edge enforces the TTL itself.** It executes a command only if
  `issued_at + ttl` has not passed, measured in server time using the
  session's clock-offset estimate. An edge with no current estimate MUST
  reject. The TTL does not depend on NTP being configured correctly on a box
  in a cabinet. The limit holds until the write is sent: a command that
  waits for the device past it ends as `EXPIRED`. `REQ-CMD-001 integration`
- **Duplicate ids MUST be rejected.** The edge remembers the id of every command
  it accepted for at least twice the maximum TTL and rejects a repeat. After
  a restart it rejects any command issued before it started. `REQ-CMD-005 integration`
- **Config must match.** The edge MUST reject a command whose `config_hash`
  differs from its own: the two sides disagree about what the command means. `REQ-CMD-006 integration`

A command the edge refuses produces a result naming the reason; nothing is
dropped silently. The final state follows the reason: too late, or no clock
estimate to judge lateness by, is `EXPIRED`; a duplicate id, a config
mismatch, or an unknown command is `REJECTED`.

### Execution

The edge writes, then reads the target back where the protocol allows and
reports the observed value. A read-back that differs from the written value
MUST be reported as `FAILED`, not `EXECUTED`. A read-back that fails after
the device acknowledged the write MUST be reported with reason
`readback_failed`, which the journal and the UI show as unknown, like
`outcome_unknown`: as `EXECUTED` when the command awaits feedback, which
then decides, and as `FAILED` otherwise. When a `feedback_tag` is declared, `CONFIRMED`
additionally requires that tag to reach the expected state within
`feedback_timeout`. `REQ-CMD-007 integration`

A write that times out, or whose connection closes before the device
answers, may have executed; it is never sent again
([protocol-drivers.md](protocol-drivers.md), Supervision).
The same holds for the Modbus exceptions that do not say the request was
refused (Application Protocol V1.1b3, §7): `0x04` (an unrecoverable error
occurred while the server attempted the action), `0x05` (accepted, still
processing), and `0x0B` (a gateway's target did not answer). The edge MUST
report these as `FAILED` with reason `outcome_unknown`, never as a write
that did not happen; the journal and the UI then show it as unknown, as for
a missing result. `REQ-CMD-011 integration`

## The Command Service

The Command Service is the one component that issues commands
([ADR 0031](../decisions/0031-the-first-write-path.md)). It takes a request
— the command's path, the value, a `request_id`, and whether the operator
confirmed — from its API endpoint ([api.md](api.md#commands)).

- Before anything is issued, the Command Service MUST check the request
  against the command's definition and refuse it, naming the reason, when:
  the requester's role is below `requires_role` (`role`); confirmation is
  required and not given (`confirmation_required`); the command was issued
  less than `cooldown` ago (`cooldown`) — for a bool command, `true` was
  issued less than `cooldown` ago and is asked for again, while `false` MUST
  pass this check; the value is not of the command's
  type (`type`, `not_finite`, `not_whole`, `out_of_range`); it lies outside
  `limits` (`out_of_limits`); or it differs from the feedback tag's current
  value by more than `max_step` (`max_step`) — and when that value is not
  `GOOD`, `max_step` cannot be judged and the request is refused
  (`feedback_unknown`). A float32 value is held as the float32 it will be
  written as; one so small that this would be zero is refused
  (`out_of_range`). A refused request is journaled as `REJECTED` with that
  reason and is never sent. The cases are pinned in
  [`conformance/commands.yaml`](../../conformance/commands.yaml). `REQ-CMD-013 integration`
- The journal MUST be append-only — the store itself refuses to change or
  delete a record — and a command that has no final state when the
  Command Service starts MUST be journaled as `FAILED` with reason
  `outcome_unknown` before anything else happens; it is never sent again. `REQ-CMD-014 integration`
- Every request MUST carry a `request_id`, a key the client makes new for
  every command it means to send. A request whose `request_id` is already
  journaled MUST NOT issue anything: with the same command and value it is
  answered with the first command's record, otherwise it is refused
  (`request_id_reused`). The key is kept in the journal, so this holds
  across restarts. A double-click, or an HTTP request sent again, never
  writes twice. `REQ-CMD-015 integration`
- A request or a change of manual mode that carries a `mark`, the server's
  time as its sender last heard it, MUST be refused when that mark is more than
  10 s old, before anything is journaled, so the same `request_id` can be sent
  again. TTL does not cover this: it starts when the request is received. The
  mark holds the server's run, its steady clock, and its wall clock, and each
  must agree: a restart, a wall clock set back or far enough forward, a
  computer that slept, and a mark that cannot be read are all refused. A
  command MUST also be refused when its mark is older than the last issue of
  the same command, or than the start of the Command Service, except `false` of
  a bool command: this rule never holds a stop back. Where `false` starts or
  opens something, an old `false` may still run up to 10 s late, so author the
  command with `true` as the start. The answer to an issued
  command carries a new mark, so one person's next setpoint is not refused. A
  `request_id` already journaled is answered as `REQ-CMD-015` says, whatever
  its mark. What this guarantees: of the requests that carry a mark, none that
  was confirmed before the last issue of the same command runs after it, except
  such a `false`. What it does not: anything about a request without a mark, a
  rule's command included, about two different commands that write to one
  target, or about the order of two changes of manual mode less than 10 s apart. `REQ-CMD-034 integration`
- Once a command may have left the Command Service, a failure to read its
  record MUST be reported as an unknown outcome with the `request_id`, and with
  the command's id when it is known, never as a command that was not sent. The
  same holds when the journal cannot tell whether the `request_id` was used. `REQ-CMD-035 integration`
- Every reason a command can end with MUST have one plain sentence for the
  person at the screen, naming what happened and, where it helps, what to
  check, with no code, field name, or milliseconds in it; a wait reads in whole
  seconds. That includes every status with which a driver reports a refusal.
  A sentence MUST be true for every case its reason covers. The sentences live
  in one place, `iron-domain`, and the record carries the sentence beside the code
  ([api.md](api.md#commands)). `REQ-CMD-036 unit`
- The edge MUST report `CONFIRMED` only when the feedback tag's value is
  `GOOD` and, for a numeric command, within `feedback_tolerance` of the
  written value, or for a bool equal to it. The cases are pinned in
  [`conformance/commands.yaml`](../../conformance/commands.yaml). `REQ-CMD-016 unit`
- A value read before the device answered the write MUST NOT confirm the
  command: a pump that tripped since the last scan still reads as running.
  A polled value is as old as the request that read it, and a derived one as
  old as its oldest input. An OPC UA server sends only changes, stamped by
  a clock that may be wrong, so no change it sends confirms: the driver
  reads the feedback node after the write, after each change, and while the
  two differ (`REQ-DRV-040`); only such a read confirms. This age
  only decides what confirms, never the published timestamp. So `feedback_timeout` has to be longer than the
  `scan_rate` of the feedback's slowest input that is read, not sent by the device;
  `iron validate` warns when it is not (`IRON-W005`). `REQ-CMD-033 integration`

### A stop is never held back

A cooldown protects a motor from starts that follow each other too closely;
nothing is protected by refusing to stop it. So a bool command's cooldown
runs from the last `true` it issued to the next one, whatever was issued
between them — start, stop, start is still one start per cooldown — and
the cooldown never refuses `false`, sent by a person, a rule, or a schedule.
The role, the confirmation, and manual mode still apply to it. A rule's
start that falls inside the cooldown is refused and not sent again later, and
the rule's alarm says so.
A numeric command's cooldown covers every value, `0` included: IRON cannot
know which number stops a machine. For equipment that must stop at any
moment, declare a bool command to run it, beside the setpoint.

While the device is busy, a stop drops the waiting start it cancels
(`REQ-EDG-036`), so a pulse sent as `true` and then `false` of one command
may be shortened to `false`: a pulse belongs in the PLC.

Where `false` is the value that starts something — a normally closed
contact, a bypass that opens on `false` — `cooldown` does not hold that
start back, and it does hold back the `true` that stops it. Make `true` the
start: invert the signal in the PLC, or give the PLC a run bit of its own.
Where that cannot be done, set no `cooldown` and let the PLC limit the
starts. For such a command the `true` that a later `false` drops while the
device is busy is the stop; the last order given still wins.

### In simulation

Under `iron server --sim` and `iron dev` the simulator stands in for every
device a command targets ([cli.md](cli.md#iron-dev)). A command's write
MUST go to the simulator, which holds the value as the device would and
reads it back; no device connection is opened (`REQ-CLI-005`). When the
command's feedback tag is simulated, it MUST stop following its generator
and move to the written value: a numeric command with `limits` ramps so
the whole span takes half of `feedback_timeout`; a bool, or a numeric
command without `limits`, steps after half of `feedback_timeout`, at most
one second. The whole loop — issue, write, feedback, `CONFIRMED` — is
visible in development without a device. `REQ-CMD-017 integration`

## Rules: the automatic operator

A rule watches tags and, when its condition starts or stops holding,
sends one declared command with one literal value — the request an
operator at a screen would make. It is for a site whose devices run no
logic of their own ([ADR 0039](../decisions/0039-the-automatic-operator.md)).
Rules are declared under the command they drive; the file stays optional.

```yaml
site:
  vent_setpoint:
    # ...the command's fields, as above
    protection: "Vent motor end-stops and thermal relay in the node's cabinet"
    rules:
      zone_1_hot:
        when: "zone_1.air_temperature > 28"
        until: "zone_1.air_temperature < 26"
        on_delay: 30s
        off_delay: 60s
        value: 50
        release: 0
```

| Field | Meaning |
|---|---|
| `when` | Bool expression over tags ([expressions.md](expressions.md)): the rule becomes active when it holds; required |
| `until` | Bool expression: an active rule is released when it holds; without it, when `when` stops holding. Two thresholds are the rule's hysteresis |
| `on_delay` / `off_delay` | How long the change must hold first, as for an alarm; default `0s` |
| `value` | Literal the rule sends when it becomes active; required |
| `release` | Literal it sends when it is released; without it, release sends nothing |
| `protection` (on the command) | The hardware that limits the equipment when a write is wrong — end-stops, a thermal relay, a float switch |

A rule's path is its command's path and its name
(`site.vent_setpoint.zone_1_hot`).

- A rule MUST be active or released, released at every start of the
  server. A released rule wants to become active when `when` holds and
  `until` does not; an active rule wants to be released when `until`
  holds, or when `when` stops holding if it has no `until` — so `until`
  wins when both hold, and two thresholds cannot chatter. A condition
  counts only when every tag it references is `GOOD`; otherwise the
  rule neither activates nor releases, and a pending delay starts over.
  The change takes effect when it was wanted for `on_delay` (to become
  active) or `off_delay` (to be released), as an alarm's delays
  (`REQ-ALM-007`). The cases are pinned in
  [`conformance/rules.yaml`](../../conformance/rules.yaml). `REQ-CMD-019 unit`
- A rule MUST send a command only when it becomes active (`value`) or is
  released (`release`) — once per change, never while it stays — as a
  request to the Command Service with every check of
  [The Command Service](#the-command-service) and `confirmed` false. A
  refused request is journaled as `REJECTED` like any other and is not
  retried; the rule sends again only at its next change. `REQ-CMD-020 integration`
- A rule MUST act as the identity `rule:<rule path>` with role
  `operator`, and the journal records exactly those; a user name cannot
  hold a colon, so no login is a rule. `REQ-CMD-021 integration`
- `iron validate` MUST reject a rule whose `when` or `until` is not a bool
  expression over existing tags (the expression codes), that lacks `value`
  or both `when` and a [schedule](#schedules), or whose `value` or `release` the command would refuse for
  its type or `limits` (`IRON-E056`); and a rule on a command that
  requires confirmation or a role above `operator`, which was declared
  for a person (`IRON-E057`). It MUST warn when a command with rules
  declares no `protection`, or a blank one (`IRON-W004`). `REQ-CMD-022 unit`
- An operator MUST be able to put an area, a command, or one rule in
  **manual**, and take it out again ([api.md](api.md#commands)). While a
  rule, its command, or its command's area is in manual, the rule MUST
  NOT send anything, and the Command Service MUST refuse a request from
  that rule (`manual`). Every change of manual mode is journaled in the
  command journal — scope, on or off, who, role, reason, time — before it
  takes effect, survives a restart, and is shown with the command. It is
  operating state, like shelving, not an adjustment: the config hash does
  not change. Leaving manual sends nothing; the rule acts at its next
  change. `REQ-CMD-023 integration`
- `iron validate` MUST compare the numeric values the rules of one command
  send with its `max_step` and with what its feedback tag can read (its
  `range`). It MUST reject (`IRON-E059`) values no chain of steps connects,
  a step being at most `max_step` plus `feedback_tolerance` — once the
  command stands at one, the other is always refused — and a value no
  readable position is within `max_step` of. It MUST warn (`IRON-W090`)
  when a value is refused from some readable positions only: a person may
  have left the equipment there. `REQ-CMD-030 unit`

- At start a rule on a condition or a window, on a command with `max_step`,
  MUST stay released until the feedback tag is `GOOD` for the first time:
  only then can the check be judged. What it wants is evaluated at that
  moment, so a condition or a window that has passed sends nothing. An `at`
  does not wait. Feedback lost later refuses the command
  (`feedback_unknown`) and raises the alarm below. `REQ-CMD-032 unit`

### When a rule's command does not take effect

A rule has nobody at a screen to see a refusal, so the site is told through
the alarm journal and its [notifications](notifications.md). The choices
are in [ADR 0048](../decisions/0048-a-rule-that-fails-raises-an-alarm.md).

- When the latest command of a rule or a schedule ends any other way than
  `CONFIRMED`, or `EXECUTED` where that is final, the server MUST raise the
  system alarm `failed`, priority 1, on the system tag
  `_iron.server.rules.<rule path>`. That covers a refusal by any check but
  `manual`, `REJECTED`, `EXPIRED`, `FAILED` with an unknown outcome
  included, and a command that could not be journaled. Each failed command
  is one activation, however often its outcome is read; a command a newer
  one of the same rule replaced is not judged. An outcome recorded while
  the server was stopping or at its next start (`REQ-CMD-014`) counts at
  that start. `REQ-CMD-028 integration`
- The alarm MUST return to normal when a later command of the same rule
  takes effect, and when the rule, its command, or its area is put in
  manual: a person has taken over. While in manual it MUST NOT be raised.
  Leaving manual does not raise it again, now or at a later start, for a
  command sent before the rule was in manual, and a restart keeps it as it
  was.
  A late result that corrects an unknown outcome (`REQ-CMD-010`) raises
  the `correction` alarm and leaves this one. `REQ-CMD-029 integration`
- A rule is **blind** while it cannot decide: a tag in its condition is not
  `GOOD`, it still waits for its first feedback (`REQ-CMD-032`), or, for a
  schedule, the site's local time is not known (`REQ-CMD-025`,
  `REQ-CMD-026`). When a rule has been blind for 5 minutes without a break
  the server MUST raise the system alarm `blind`, priority 1, on the system
  tag `_iron.server.rules`, and name the rule in its log. It is one alarm
  for the site, judged once a minute: rules blinded together are one
  activation, a rule that goes blind later is a new one. It MUST return to
  normal when no rule is blind. A rule in manual is not counted. The times
  start over at a restart, so a rule still blind after it is announced again. `REQ-CMD-031 unit`

### Schedules

A rule may run on the clock instead of on tags: in place of `when` it
names a window or a moment of the site's local time, as plain data, not
an expression ([ADR 0041](../decisions/0041-schedules.md)).

```yaml
site:
  grow_lights:
    # ...the command's fields
    rules:
      daylight:
        from: "06:00"
        to: "20:00"
        days: "mon-fri"
        value: true
        release: false
  drain_valve:
    # ...the command's fields
    rules:
      night_close:
        at: "02:00"
        value: false
```

| Field | Meaning |
|---|---|
| `from` / `to` | A window of local time, `"HH:MM"`; `to` may be `"24:00"`, and a `to` before `from` ends the next day. The rule is active inside it: it sends `value` when the window opens and `release` when it closes |
| `at` | A moment of local time, `"HH:MM"`: the rule sends `value` when it comes; `release` does not apply |
| `days` | The days a window opens or an `at` comes: names `mon` to `sun`, ranges, and commas (`"mon-fri"`, `"sat,sun"`); every day without it |

Everything else about rules holds for a schedule: it sends once per
change through every check, as `rule:<path>`, and not in manual.

- A window rule MUST be active exactly while the site's local time is
  inside one of its windows, changing as `REQ-CMD-019` with no delay. An
  `at` rule MUST send `value` at the first evaluation whose local time is
  at or after `at` on one of its days when the evaluation before it — in
  the same run, with a trusted clock — was before `at` or on an earlier
  day, and at most once per local date. So in a DST gap a window or an
  `at` inside the skipped hour takes effect at the first local time after
  it, and a window wholly inside it does not hold that day; in a repeated
  hour an `at` fires once and a window holds whenever the local clock
  reads inside it, so one wholly inside the repeated hour opens twice.
  The cases are pinned in [`conformance/rules.yaml`](../../conformance/rules.yaml). `REQ-CMD-024 unit`
- While the clock is untrusted ([deployment.md](deployment.md#the-clock))
  a schedule MUST neither activate nor release and MUST NOT send an `at`;
  a clock whose trust cannot be checked counts as trusted, as for
  samples. Missed schedules are never replayed: a server that starts —
  after a power cut or any restart — or whose clock becomes trusted
  inside a window sends that window's `value` once, outside one sends
  nothing, and an `at` whose time passed while the server was down or
  its clock untrusted is not sent. `REQ-CMD-025 unit`
- The site's local time MUST be the server box's OS time zone — `TZ`,
  else `/etc/localtime`, set with `timedatectl set-timezone` — read at
  start and named in the log. When it cannot be determined, schedules
  send nothing for the run and the log says so. `iron explain` names this
  time base for every command with a schedule. `REQ-CMD-026 unit`
- `iron validate` MUST reject a schedule that is not exactly `at`, or
  `from` and `to`; a time not `"HH:MM"` (`"24:00"` only as `to`); a `to`
  equal to its `from`; `days` that are not names, ranges, and commas;
  `release` on an `at`; and `when`, `until`, `on_delay`, or `off_delay`
  on a schedule (`IRON-E058`). `REQ-CMD-027 unit`

## Audit policy — availability over centralized logging

Every command MUST be journaled before it is sent. But "journaled" means a
**local append-only journal on the iron-server host** (fsync'd file or local
table), not a synchronous write to the central historian. `REQ-CMD-002 integration`

- Journal append fails (local disk failure) → command is refused. This is the
  only condition that blocks control, and it means the host itself is dying.
  The journal is `commands.db` in the data directory, written with the
  record profile ([ADR 0028](../decisions/0028-one-way-to-open-a-store.md)).
- Historian (TimescaleDB) unavailable → commands still work; the journal
  syncs to the historian when it returns. (The sync is not built yet: the
  local journal is the whole audit record today.) **An operator must be able to stop a
  pump while the database server is being rebooted.** Loss of central audit
  sync is an alarm-worthy event, not a reason to freeze the plant.

Audit records are immutable and complete:

```
2026-03-24T14:23:11Z  arman@plant.kz  COMMAND  reactor_01.pump_start → true
  role: operator  ip: 192.168.20.15  confirmed: true  result: CONFIRMED
  previous_value: false  feedback: pump_01.running=true after 1.2s

2026-03-24T14:23:45Z  arman@plant.kz  COMMAND  reactor_01.pump_start → true
  result: FAILED  reason: "PLC exception 02 (illegal data address)"
```

## Authentication strength vs. urgency

Confirmation requirements must scale with *consequence*, but never against
*urgency*:

- `requires_confirm` — appropriate for any state-changing command.
- A second factor is deferred ([deferred.md](../business/deferred.md)).
- **Two-factor prompts MUST NOT be configurable on emergency or protective
  commands.** Forcing an operator to find a phone and type a code while a
  reactor overheats is a hazard, not a control. (The deeper truth: a true
  emergency stop is a hardwired circuit and was never IRON's job — see below.) `REQ-CMD-003 integration pending`

## What the command path is not

- **Not a safety system.** Emergency stops, trips, and SIL-rated interlocks are
  hardwired or live in safety PLCs. IRON observes their state; it is never the
  channel that actuates them. A `reactor_01.emergency_shutdown` button in a
  SCADA UI, if a plant chooses to have one, is a *request* to the PLC's own
  shutdown logic — the PLC sequence is the protection, IRON is one way to ask
  for it.
- **Not a controller.** A rule ([above](#rules-the-automatic-operator))
  is an operator that does not sleep: it sends a literal value when a
  condition changes, through this same pipeline. Closed-loop control,
  anything faster than a few seconds, and protection belong next to the
  process ([guides/hardware.md](../guides/hardware.md)).
  Alarms never act, and nothing in an alarm starts a rule.
