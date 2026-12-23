---
status: draft
type: spec
depends-on: [tag-model, edge-agent, command-path, expressions, config-lifecycle]
---

# Alarm Engine

Alarms are how the system talks to humans about abnormal conditions. IRON's
alarm design follows the vocabulary and lifecycle of **ISA-18.2** (Management
of Alarm Systems for the Process Industries) — the standard that exists because
badly designed alarm systems have contributed to real industrial accidents.

## The prime rule: alarms notify, they never act

An IRON alarm MUST NOT trigger a command. No `action:` field exists in alarm
configuration, deliberately. `REQ-ALM-001 unit`

Why this is non-negotiable:

1. **Architecture.** The alarm engine is a READ-path consumer. An alarm that
   sends a command entangles READ and WRITE — the exact monolith mistake IRON
   exists to refuse ([read-write-separation.md](read-write-separation.md)).
2. **Physics.** An automatic protective reaction (trip, interlock, emergency
   shutdown) must not have a network, a broker, and two processes between cause
   and effect. That logic belongs in the PLC scan cycle — and for
   safety-rated functions, in a dedicated safety PLC. IRON *observes* interlock
   and trip states as tags; it is never the mechanism that enforces them.

If you find yourself wanting `alarm → command`, the correct designs are:

- **Protective action** → implement in the PLC / safety system; expose its
  status as a tag so IRON can display and historize it.
- **Operator-mediated response** → the alarm notifies; a human sends the
  command through the full WRITE path with RBAC and audit.

## Where alarms are evaluated

| Level | Component | Responsibility |
|---|---|---|
| Detection | Edge agent | Evaluate limits on every scan, before deadband; publish ACTIVE/RTN transitions; keep working during network loss ([edge-agent.md](edge-agent.md)) |
| Management | iron-server | State machine, acknowledgment, shelving, suppression, escalation, notification routing, alarm history |

Detection lives at the edge because the edge is the component guaranteed to be
alive next to the process. Management lives at the server because it needs
humans, history, and routing.

One exception, stated rather than hidden: an alarm on a tag that no single
edge owns — a derived tag whose inputs span several edges — is detected by the server, because no edge sees it ([tag-model.md](tag-model.md)). Such an alarm does not
survive loss of the server, and `iron validate` warns when it is priority 1.

- The server MUST detect the alarms of every derived tag it evaluates
  ([tag-engine.md](tag-engine.md#server-derived-tags)) with the
  [detection semantics](#detection-semantics) the edge uses, on every
  result before the publish filter, and hand each transition to the
  [alarm journal](#the-alarm-journal) as an alarm event exactly like one
  received from an edge. `REQ-ALM-009 unit`

## Alarm state machine (ISA-18.2)

![Alarm lifecycle: the ISA-18.2 four-state machine](../assets/alarm-lifecycle.svg)

```
            limit crossed                 operator ack
  NORMAL ───────────────► UNACK_ACTIVE ───────────────► ACK_ACTIVE
     ▲                        │                              │
     │                        │ condition clears             │ condition clears
     │ operator ack           ▼                              ▼
     └─────────────── UNACK_RTN  ◄───────────────────────  NORMAL
                      (returned to normal, not yet acknowledged)
```

The state is two facts about the alarm — is its condition **active**, and
is there an activation the operator has **not acknowledged** — and the four
states are their combinations:

| Condition | Unacknowledged | State |
|---|---|---|
| inactive | no | `NORMAL` |
| active | yes | `UNACK_ACTIVE` |
| active | no | `ACK_ACTIVE` |
| inactive | yes | `UNACK_RTN` |

Three further facts are independent of the state and say whether the alarm
is **annunciated** — shown in the active list and passed to notification:
**shelved** (an operator silenced it for a bounded time), **out of service**
(an engineer removed it, for maintenance), and **suppressed**
([Suppression at the server](#suppression-at-the-server)). An alarm is annunciated when it is none of the
three. Detection, state, and the journal continue for an alarm that is not
annunciated; it is listed in the shelved, out-of-service, or suppressed
list instead.

Acknowledgment and the other operator actions change alarm state, never
machine state: they are not commands and do not pass the WRITE path.

## The alarm journal

The server keeps, for every configured alarm, its state and an append-only
**journal** of everything that happened to it. The journal is the alarm
history operators review; the alarm events themselves are also stored by
the historian ([historian.md](historian.md)), which knows nothing of
acknowledgment. Where each lives is decided in
[ADR 0019](../decisions/0019-alarm-journal-store.md).

### Applying alarm events

Alarm events arrive at least once, late, and in any order across lanes and
sessions (`REQ-TRN-003`, `REQ-TRN-004`). The state machine is defined so
that no arrival order corrupts it:

- An alarm event whose identity `(tag, alarm, transition, ts)` the journal
  has already applied MUST change nothing and add no entry, including after
  a server restart. `REQ-ALM-010 integration`
- An event is **newer** than an alarm's condition when its `ts` is later
  than the `ts` of the event that last set the condition, or equal to it
  and the event is `ACTIVE`. The condition MUST follow the newest event
  only: a newer `ACTIVE` makes the condition active, a newer `RTN` makes it
  inactive, and an event that is not newer — a **late** event — changes no
  condition. `REQ-ALM-011 unit`
- Every `ACTIVE` event the journal applies, newer or late, MUST make the
  alarm unacknowledged: it is an activation the operator has not seen. A
  late activation that already returned to normal therefore shows as
  `UNACK_RTN`, never as nothing. This errs on the safe side: a distinct
  activation that arrives late is announced again rather than hidden
  behind an acknowledgment given before it was known. `REQ-ALM-012 unit`
- Each applied event MUST add one journal entry carrying the event's tag,
  alarm, transition, `ts`, whether it was late, and the state after it. `REQ-ALM-013 unit`
- An alarm event for a tag or alarm the server's configuration does not
  define MUST be counted and otherwise ignored by the journal, as samples
  for unknown tags are ([transport.md](transport.md#session)). `REQ-ALM-014 unit`
- A gap marker with `alarm_events_lost` MUST add a journal entry naming the
  edge, the areas, and the interval, and that entry is annunciated: alarm
  states in those areas may be wrong until their next event, and the
  operator is told so. The journal does not guess the lost transitions. `REQ-ALM-015 unit`

### Operator actions

Every operator action takes the identity and the role of who performs it
([security.md](security.md)); authentication and the site-wide role
check ([security.md](security.md#roles)) happen before the journal is asked, and the journal records what it is
given. Roles are ordered viewer < operator < engineer < admin.

| Action | Minimum role | Allowed when | Effect |
|---|---|---|---|
| acknowledge | operator | the alarm is unacknowledged | `UNACK_ACTIVE` → `ACK_ACTIVE`, `UNACK_RTN` → `NORMAL` |
| shelve | operator | priority 2–4, not out of service; a reason and a duration from 1ms to 8h | shelved until now + duration; shelving a shelved alarm replaces its expiry |
| unshelve | operator | the alarm is shelved | shelved no longer |
| remove from service | engineer | not shelved, not out of service; a reason | out of service, with no expiry |
| return to service | engineer | the alarm is out of service | in service again |

- Each action MUST be refused, changing nothing and adding no entry, unless
  the table allows it; the refusal names the rule. An action that is
  allowed MUST add one journal entry with the identity, the role, the time,
  the reason or expiry where the action has one, and the state after it. `REQ-ALM-016 unit`
- A shelve MUST end by itself at its expiry, whether or not anything else
  happens: the journal adds an expiry entry timestamped with the expiry
  time, not the time it noticed, and a state read at or after the expiry
  never reports the alarm shelved. `REQ-ALM-017 unit`
- The expiry is a wall-clock time. A clock stepped forward ends a shelve
  early, which shows the alarm sooner; a clock stepped back lengthens it
  by the step, which the 8 h bound does not cover. A site whose clock
  can step back by more than a shelve is one without NTP or an RTC
  ([deployment.md](deployment.md#the-clock)).

### Suppression at the server

- The server MUST evaluate `suppressed_when` whenever a tag it reads
  changes, with the rules of [expressions.md](expressions.md) (`REQ-EXP-008`:
  any referenced tag not `GOOD`, or no value, means it does not hold), and
  add a journal entry each time an alarm enters or leaves suppression. An
  alarm enters suppression as soon as the condition holds. It leaves only
  when the condition has not held for the alarm's whole `on_delay`, counting
  only the time in which the alarm's own tag had a value that is not `BAD`:
  a `BAD` tag pauses the count, and only the condition holding again
  starts it over. Within one batch, suppression is brought
  up to date before the batch's alarm events are applied. A restart keeps
  the suppression the journal holds and starts the time over. `REQ-ALM-018 unit`
- An activation that began and returned to normal while the alarm was
  suppressed, with nothing left unacknowledged from before, MUST leave the
  alarm `NORMAL`: nobody was told, so there is nothing to acknowledge. An
  alarm still active when it leaves suppression is a new activation,
  unacknowledged even if it was acknowledged earlier. A late event keeps
  the rule of `REQ-ALM-012`. `REQ-ALM-023 unit`

So `on_delay` counts only while the alarm could be announced. "Motor
current low", suppressed while the motor stands, has its whole `on_delay`
to clear after a start; a motor that runs dry is announced `on_delay` after
every start. A controller that stops answering does not announce the
alarms of the equipment that stood still: its
[`offline` alarm](#a-lost-connection) does. The edge judges the limit
without knowing about suppression, so an alarm whose `off_delay` is longer
than its `on_delay` may still be active, and is announced, when the
`on_delay` ends: give a suppressed alarm an `off_delay` no longer than its
`on_delay`. An alarm without `on_delay` can still be announced at a motor
start, because it leaves suppression at once. The time is the server's wall
clock, so a clock stepped forward can end the wait early. A count paused by
a `BAD` tag survives a long gap, so a motor that was restarted unseen in
that gap may be announced early.

### A lost connection

Nobody configures an alarm for a dead controller, and the alarms on its
tags cannot tell: without a value they hold their state (`REQ-ALM-008`).
So every connection a tag reads through has two built-in alarms, on the
system tag `_iron.server.connections.<alias>`, held by the journal and
[notified](notifications.md) like a configured alarm. The choices are in
[ADR 0068](../decisions/0068-a-lost-connection-raises-an-alarm.md).

- The server MUST keep one count for each connection, from its `online` tag
  ([protocol-drivers.md](protocol-drivers.md#system-tags)): time `false`
  adds to it, time `true` takes away, never below 0 and never above 60 s.
  It raises the alarm `offline`, priority 1, when the count reaches 60 s,
  and returns it to normal when the count is back at 0. A plain outage is
  therefore announced after 60 s and over 60 s after a steady return, a
  link that is down more than it is up is one alarm, and breaks no longer
  than the time between them raise none. It is one alarm for the connection,
  however many tags it carries.
  A restart keeps the alarm: the count starts at 60 s where it stands and
  at 0 where it does not, so a connection still dead is announced 60 s
  after the start, and a standing one is not repeated. `REQ-ALM-024 integration`
- While the connection is online, the server MUST raise the alarm
  `silent`, priority 2, when no tag of one device behind it has had a
  value that is not `BAD` for 5 minutes, or for the longest `max_age` of
  the device's tags where that is longer. For MQTT a device is the tags
  that share a topic; for any other protocol it is all tags of the
  connection. It is one alarm for the connection, judged once a minute: a
  device that falls silent later is a new activation. The log names the
  tags. It returns to normal when no device is silent. While the
  connection is offline nothing about its devices is known: the alarm stays
  as it is, acknowledgment included, and the times stand still. A restart
  does not clear it, but starts the times over, so a device still silent
  after it is announced again. `REQ-ALM-025 unit`

A link that is down less than half of the time raises no `offline`: the
`BAD` values show it, and `silent` a device that stays without a value.

A lost network switch gives one alarm for each connection behind it, not one
for the switch. With `--sim` no connection is opened, so neither is raised.

### Annunciation and notification

- An entry is **annunciated** when it makes an annunciated alarm newly
  demand attention: an applied `ACTIVE` event on an annunciated alarm, or an
  unacknowledged alarm becoming annunciated again — unshelved, expired,
  returned to service, or no longer suppressed — and the entry for lost
  alarm events. The journal MUST mark these entries, and only these. `REQ-ALM-019 unit`
- The journal MUST hand every entry, in journal order and only after it is
  committed, to each notification hook, with the alarm's state and its
  tag's current state when the entry is about one alarm. A hook receives data and returns
  nothing: it cannot refuse, delay, or change an entry, and it holds no
  handle that writes. Delivery, retries, escalation, and making a failed
  delivery visible (`REQ-ALM-003`) are the channel's, behind the hook. `REQ-ALM-020 unit`

### Persistence

- The journal and the state of every alarm MUST be committed to durable
  storage before the server acknowledges the transport delivery that caused
  them ([tag-engine.md](tag-engine.md#intake)), and an operator action
  before it is reported done. A restarted server MUST resume with the state
  and the journal it had committed. Entries are never edited or deleted. `REQ-ALM-021 integration`
- Flood state (below) is not persisted: after a restart the count starts
  over.

## Alarm definition

```yaml
# in config/tags/reactor_01.yaml
alarms:
  high:
    limit: 180
    priority: 2
    message: "High reactor temperature"
    deadband: 1.0          # alarm hysteresis: clears at 179.0, not 179.99
    on_delay: 3s           # condition must hold 3s before ACTIVE (anti-chatter)
    # Optional ISA-18.2 rationalization fields:
    cause: "Cooling water flow loss or exothermic excursion"
    consequence: "Product degradation above 185°C"
    operator_action: "Verify cooling pump P-101, reduce feed rate"
```

| Field | Required | Meaning |
|---|---|---|
| `limit` | yes, analog tags | Threshold in engineering units (within tag `range`) |
| `state` | yes, `bool` tags | The alarming state (`true` or `false`) — discrete alarms (trip, power loss) have no threshold. Exactly one of `limit`/`state` per alarm |
| `priority` | yes | 1 (critical) – 4 (low); drives sort order, color, [notification policy](notifications.md#routing-and-escalation) |
| `message` | yes | What the operator sees |
| `deadband` | no | Hysteresis for clearing — prevents chatter at the limit |
| `on_delay` / `off_delay` | no | Time qualification before transition |
| `suppressed_when` | no | Boolean expression; see flood control below |
| `adjustable` | no (default `true`) | Whether `limit`, `deadband`, and the delays may be tuned on a running site ([config-lifecycle.md](config-lifecycle.md)) |
| `cause` / `consequence` / `operator_action` | no | Rationalization; displayed in the alarm detail view |
| `evidence` | no | Which document a fact comes from — [config-lifecycle.md](config-lifecycle.md#evidence-where-a-fact-comes-from) |

`iron validate` enforces: limits within range, ordering
(`low_low < low < high < high_high`), priorities in 1–4, and that `limit`
appears only on analog tags and `state` only on `bool` tags.

*(This discrete-alarm form was surfaced by writing
[examples/greenhouse](../../examples/greenhouse/README.md) — the example
exists precisely to catch what the prose missed.)*

## Detection semantics

What "the limit is crossed" means, exactly — the part of the alarm engine
that runs at the edge on every scan and that the
[conformance vectors](../../conformance/README.md) pin down.

- On a numeric tag an alarm MUST be named `low_low`, `low`, `high`, or
  `high_high`; the name gives the direction. On a `bool` tag the name is
  free and `state` gives the alarming state. `REQ-ALM-004 unit`
- A `high` or `high_high` alarm MUST become active when the value is at or
  above its limit; a `low` or `low_low` alarm when the value is at or below
  it. The limit itself is in alarm. `REQ-ALM-005 unit`
- An active alarm MUST clear only when the value has moved back past the
  limit by the alarm's `deadband`: at or below `limit − deadband` for a high
  alarm, at or above `limit + deadband` for a low one. With no `deadband` it
  clears as soon as the value is strictly back on the normal side. `REQ-ALM-006 unit`
- With `on_delay`, the condition MUST hold continuously for that long before
  the alarm becomes active; with `off_delay`, the clear condition likewise.
  A condition that lapses during the delay starts over. The transition is
  timestamped at the moment the delay elapsed. `REQ-ALM-007 unit`
- A sample with quality `BAD` MUST NOT change an alarm's state in either
  direction, and it cancels a delay in progress: an unreadable sensor is
  neither evidence of an alarm nor of its absence. The quality change is
  itself published and visible ([edge-agent.md](edge-agent.md)). `UNCERTAIN`
  samples are evaluated normally. `REQ-ALM-008 unit`

## Alarm flood control

The most common failure of real alarm systems is not a missed alarm — it is
2,000 alarms in one minute after a section trip, burying the one that matters.

- **Shelving.** An operator may shelve a nuisance alarm for a bounded time
  — at most 8h ([Operator actions](#operator-actions)). Shelving is
  journaled, visible in a "shelved" list, and expires automatically.
  Shelving MUST NOT be available for priority-1 alarms. `REQ-ALM-002 unit`
- **Suppression by design.** An alarm can declare a suppressing condition:
  `suppressed_when: "pump_01.running == false"` — a "low flow" alarm is
  meaningless when the pump is intentionally off. The condition is a boolean
  [expression](expressions.md) over tags, evaluated by the server.
  Suppressed alarms are still detected but not annunciated; they appear in a
  "suppressed" list. When the condition ends, the alarm's `on_delay` starts
  ([Suppression at the server](#suppression-at-the-server)). Suppression fails toward annunciation: if any tag the
  condition reads is not `GOOD`, the alarm is **not** suppressed. Detection
  at the edge is unaffected, so the edge's local notification channel
  ignores suppression — during a server outage, more alarms is the safe
  direction.
- **Flood detection.** If annunciation rate for an area exceeds a threshold
  (default: 10 alarms / 10 min / operator station, per ISA-18.2 guidance), the
  UI collapses to a priority-sorted summary view and the event is itself logged
  — flood episodes are reviewable afterwards. Until operator stations exist,
  v1 counts per area: an area MUST be in flood while more than 10
  annunciated alarm-event entries of its alarms were journaled within the
  trailing 10 minutes of server time, and the journal adds an annunciated
  entry when an area enters flood and another when it leaves. Flood changes
  what the UI shows; it never suppresses an alarm or a notification. `REQ-ALM-022 unit`
- **First-out.** Alarm groups MAY declare first-out behavior: in a trip
  cascade, the first alarm in the group is flagged as the probable initiator.

## Escalation and notification

Who is told, when, through which channel, and what happens when the
message cannot get through is specified in
[notifications.md](notifications.md): recipients and escalation policies in
the optional `config/notifications.yaml`, Telegram as the first channel, a
persistent outbound queue, and a liveness signal so that silence is never
mistaken for "all clear". Channels are pluggable (Telegram first, then
email/SMS/webhook).
Channel failures are logged and retried; a notification failure MUST be visible
in the UI ("escalation delivery failed"), never silent. `REQ-ALM-003 unit pending`

## Metrics

The alarm engine tracks and displays its own health, because an unhealthy alarm
system is a process hazard: annunciation rate per operator, % time in flood,
top-10 most frequent alarms (chattering candidates), shelved count and ages,
stale alarms (active > 24h). These map to the ISA-18.2 performance metrics and
are first-class dashboard widgets, not an afterthought.
