---
status: proposed
type: decision
---

# ADR 0068 — A lost connection raises an alarm nobody has to configure

## Context

When a PLC stops answering, its tags turn `BAD` and their alarms hold their
state, so the alarm list stays empty and no message is sent: the worst
failure of a site was its quietest. The connection's `online` tag showed it
only to someone who was looking, and no alarm can be configured on an
`_iron` tag.

## Decision

- **Every connection a tag reads through has two built-in alarms**,
  `offline` and `silent`, in the one list of system alarms the journal and
  the notifier already share. No file, no field.
- **`offline`** (priority 1) follows the driver's own `online` tag through
  one count from 0 to 60 s: time offline adds, time online takes away; full
  raises it, empty ends it. One lost poll or a switch that restarts wakes
  nobody, and a link that is down more than up is one alarm.
- **`silent`** (priority 2) covers what `online` cannot: a dead sensor
  behind a healthy broker, a dead slave behind a gateway. A device is an
  MQTT topic, or else the whole connection, because nothing in the
  configuration says more. It is priority 2 because one battery sensor is
  not a lost plant.
- **They are evaluated at the server**, beside the rule alarms, from the
  values it already holds, and never act.
- **A restart** continues both from the journal, and starts the times of
  `silent` over.

The rules are in
[alarm-engine.md](../specs/alarm-engine.md#a-lost-connection).

## Alternatives

- **Alarms on `_iron.*` tags in the configuration.** A site that forgot one
  is exactly the site that needs it, and each new connection would need
  another.
- **An alarm for each tag that is `BAD`.** One dead PLC would be hundreds.
- **Only `offline`.** An MQTT site would never hear about a dead sensor: its
  broker is always online.
- **A configurable delay.** No site has asked; 60 s is a choice, not a
  measurement.

## Trade-offs

- A PLC lost for less than a minute leaves no alarm, only its `BAD` values
  in history.
- A link down less than half of the time raises no `offline`; its `BAD`
  values show it, and `silent` a device that stays without a value.
- A PLC switched off on purpose is announced; the operator shelves
  nothing at priority 1, an engineer takes the alarm out of service.
- An MQTT device is announced late: its values turn `BAD` after `max_age`,
  and `silent` waits as long again. A battery sensor may skip a report.
- One dead tag among living ones on a Modbus or OPC UA connection is not
  `silent`; the tag is `BAD` on the screen only.
- Two slaves of one gateway are told apart only when they are two
  connections.
- A topic that reports only on an event, with `max_age=none` and no retained
  message, is `silent` until its first message.

## Revisit when

- A site needs another delay or priority for one connection.
- Edges run apart from the server, and a lost edge needs an alarm of its own.
