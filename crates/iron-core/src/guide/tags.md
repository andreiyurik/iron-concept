# Tags (`config/tags/*.yaml`)

The top-level key is the area; each key under it is a tag, addressed as
`area.tag`:

```yaml
zone_1:
  air_temperature:
    source: modbus://gh_node_1/holding/0x0000
    simulate: "walk:24:0.5:18:32"   # what iron dev reads instead of the device
    type: float32
    unit: "°C"
    scan_rate: 5s
    deadband: 0.3
    range: [-10, 60]
    alarms:
      low:
        limit: 8
        priority: 2
        message: "Zone 1 air temperature low"
```

- An OPC UA node is `opcua://plc_02/ns=3;s=Reactor.Temp`. Its connection takes
  `security`, `server_certificate`, and `user`; the password is only ever in
  the environment, as `IRON_OPCUA_PASSWORD_PLC_02`.
- An MQTT topic is `mqtt://broker/tele/node/SENSOR?field=DS18B20.Temperature`;
  a bool names the device's own words: `…/POWER?true=ON&false=OFF`. Copy the
  topic from the device, never guess it. The broker being up says nothing
  about the device: a tag is `BAD` after `max_age` (default `10m`) without a
  message, so set it above the device's reporting interval, and add
  `&availability=<its last-will topic>` when it has one. A command needs a
  `feedback_tag` on the topic where the device reports its state, on the
  command's connection, not on the command's own topic; an MQTT tag never
  confirms a command of another protocol. The password is `IRON_MQTT_PASSWORD_BROKER`.
- A Modbus device on RS-485 keeps `modbus://` addresses; its connection has
  `serial: /dev/ttyUSB0`, `baud`, `parity`, `stop_bits`, and `unit` instead of
  `host`. One connection per device, the line's settings repeated on each. A
  gateway that passes RTU frames has `host`, `port`, and `framing: rtu`.
- A Siemens S7 address is written as in TIA Portal without the `%`:
  `s7://plc_03/DB10.DBD4` (float32), `DB10.DBW2` (int16), `DB10.DBX0.1`
  (bool), `M0.1`, `IW64`. Its connection takes `cpu: s7-300` (or `s7-400`
  with `slot`, `s7-1200`, `s7-1500`). Take offsets from the PLC project,
  never by counting; an optimized block has none.
- A tag has exactly one of `source` (a URI: `modbus://`, `opcua://`, `s7://`, `mqtt://`, `sim://`, …) or
  `derived` (an expression over other tags).
- Fields: `source`, `simulate`, `derived`, `type`, `unit`, `description`,
  `scan_rate`, `deadband`, `range`, `scaling`, `signal`, `alarms`,
  `evidence`. Anything else is an error.
- `deadband` does not apply to a `bool` tag (it publishes on every change);
  writing one is a warning. `scan_rate` is for sourced tags only.
- Modbus addresses are zero-based offsets (`holding/0x0000`), not datasheet
  numbers (`40001`).
- Do not guess a 32-bit value's byte order. With the device reachable and
  reading it allowed, `iron probe HOST --at holding/4 --expect VALUE` (the
  `probe` tool) ranks the orders against what its display shows, and
  `--expect TAG=VALUE --write` sets the order on a configured tag. It only
  reads; use it only where reading that device is allowed.
- No implicit scaling: a raw value becomes an engineering value only through
  an explicit `scaling`. `range` says what is plausible; it converts nothing.
- Alarm limits lie inside `range` and keep their order
  (`low_low` < `low` < `high` < `high_high`). Every alarm has a `priority`
  (1–4) and a `message`. Alarms never act — they only inform.
- After `suppressed_when` ends, an alarm waits its whole `on_delay` again: set
  `on_delay` longer than the equipment takes to start.
- Do not write an alarm for a dead controller: every connection has the
  built-in alarms `offline` and `silent`.
- `sim://<generator>` is a simulated source for development; it never
  reaches a PLC, and on a real server its value is `UNCERTAIN`, never `GOOD`:
  before going live, give the tag its device's address. `iron validate` names the generator grammar in its hint;
  the full rules are in IRON's `specs/protocol-drivers.md`, section
  "Simulator addressing".
- A device tag keeps its real `source` and may add `simulate:` — the same
  generator without `sim://` — which `iron dev` and `--sim` read instead of
  the device. Give every new device tag one so the dashboard is live in
  development; a tag without one shows as unknown there. Not on a derived
  tag, and not beside a `sim://` source.
- To make simulated tags react to each other, use a process generator in
  `simulate:`: `follow:<expr>:<tau>` (lag toward an expression),
  `integrate:<expr>:<start>:<min>:<max>` (the expression is a rate per
  second), `calc:<expr>` (a number or bool). The expression reads other
  simulated tags by path; no cycles, no `scaling`.

## Evidence: where a fact comes from

When you take a fact from a document — an address from a manual, a range
from the IO list, a limit from a datasheet — say where on the tag, alarm,
command, or connection you write it, so a person can check it:

```yaml
evidence: { document: "docs/pump-manual.pdf", at: "p. 47, table 5", quote: "40012 motor current, 0.1 A" }
```

`document` (a project path, a URL, or a document code) is required; `at` is
free text (`p. 47`, `sheet 'IO', row 112`); `quote` is optional, at most 200
characters, and left out for a scan. Write them in the document's own
language. Never invent one: a fact without a source has no `evidence`.
`iron explain REF` shows it; `iron explain --area` leaves it out.
