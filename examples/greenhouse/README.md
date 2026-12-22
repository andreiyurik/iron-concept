# Example: Greenhouse

A complete, realistic IRON project for a two-zone greenhouse — the kind of
site the `greenhouse` template of `iron new` scaffolds (configuration and scenario, byte for byte). **Status:
`iron validate` accepts this project, `iron test --sim` runs its scenario,
and `iron dev` runs it on the simulator with a live dashboard; it has not
been run against real devices.** The files exist so that:

- the spec formats ([tag-model](../../docs/specs/tag-model.md),
  [command-path](../../docs/specs/command-path.md),
  [testing](../../docs/specs/testing.md)) are exercised against a real site,
  not just described;
- an automation engineer can review concrete tags and tell us what the
  greenhouse knows that we don't ([CONTRIBUTING](../../CONTRIBUTING.md));
- `iron validate` has its first fixture: **every file here MUST
  pass validation, forever** — this example goes red in CI the moment a spec
  change breaks it.

## The site

Two zones, one Raspberry Pi running the single-binary default
([deployment](../../docs/specs/deployment.md)), sensors on two ESP32 Modbus
nodes, one controllable vent, grow lights on a contactor. 15 tags (13 measured,
2 derived), 2 commands with one rule each, 1 simulation scenario.

```
examples/greenhouse/
  config/
    types/greenhouse_zone.yaml   what every zone has: air temp · humidity · VPD (derived) · soil moisture
    tags/zone_1.yaml       zone 1, one instance of it, and its CO2 sensor
    tags/zone_2.yaml       zone 2 with tighter limits, and a second soil sensor
    tags/site.yaml         outdoor temp · water tank level · pump running · power ok · vent position
    commands/vent.yaml     the vent setpoint and its rule — the WRITE surface, deliberately separate
    commands/lights.yaml   the grow lights and their schedule
    dashboards/greenhouse.yaml   the site on one screen
    connections.yaml       the two nodes: address, unit id, byte order (optional file)
  test/sim/scenarios/
    frost_night.yaml       outdoor temp falls below zero → frost alarm fires
```

Five things the example makes concrete:

- **Two zones are one type.** What the zones share is written once, in the
  starter `iron generate type greenhouse_zone --starter greenhouse_zone`
  writes; a zone's file holds its limits, its overrides, and the sensors only
  it has ([device types](../../docs/specs/device-types.md)).
- **Who controls the vent.** The ESP32 node runs the loop that moves the
  vent toward its setpoint and holds it there; IRON's one command writes
  that setpoint, and `site.vent_position` reads back what the node did.
  The rule `zone_1_hot` is the automatic operator: it sends 50 % when
  zone 1 is above 28 °C and 0 % once it is below 26 °C, through the same
  checks as a person, and an operator can put it in manual from the UI
  ([command path](../../docs/specs/command-path.md#rules-the-automatic-operator)).
  The rule `daylight` is a schedule: it switches the grow lights on at
  06:00 and off at 20:00 in the box's local time
  ([schedules](../../docs/specs/command-path.md#schedules)).
- **A computed value is a tag.** A zone's `vpd` is one `derived:` line — no
  plugin, no widget logic — and carries its own alarm
  ([expressions](../../docs/specs/expressions.md)).
- **Every device tag says what it does in development.** Beside its real
  `source`, each tag carries a `simulate:` generator — temperatures and
  humidity that wander, CO2 that rises and falls over two hours, a vent that
  steps through positions — so `iron dev` shows the whole site live with
  no device attached ([ADR 0025](../../docs/decisions/0025-simulation-beside-the-source.md)).
  The generators are independent: the vent moves when a command or the rule
  writes it, not with the temperature.
- **No implicit scaling.** The nodes publish engineering values in float
  registers, so no tag declares `scaling`; `range` only says what is
  plausible ([tag model](../../docs/specs/tag-model.md)). The byte order of
  those floats is a property of the node and lives in `connections.yaml`.

Note what the project does **not** contain — and still works, by the
[complexity budget](../../docs/specs/cli.md): no
mimics, no PLC programs, no notifications. Each of those is a layer this site
adds only when it grows. The type and the dashboard are such layers too: the
zones could be written out tag by tag, and every area has a screen without a
file.
