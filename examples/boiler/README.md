# Example: Boiler

A small, generic hot-water boiler with one burner controller on Modbus TCP
— what `iron new --template boiler` scaffolds (configuration and scenario,
byte for byte). **Status: `iron validate` accepts it, `iron test --sim`
runs its scenario, and `iron dev` shows every tag live on the simulator; it
has not been run against real devices.** Addresses and limits are
placeholders to replace with the site's own register map and the boiler's
documentation.

```
config/
  tags/boiler.yaml        water temp · pressure · flue temp · burner on · burner fault (lockout) · setpoint read-back
  commands/boiler.yaml    boiler.setpoint — 40–85 °C, at most 10 °C per write, feedback boiler.temperature_setpoint
  dashboards/             the boiler on one screen
  connections.yaml        the burner controller
test/sim/scenarios/
  overheat.yaml           water heats past both limits, the burner locks out
```

The burner controller runs the firing loop and the safety chain; IRON only
moves its setpoint, and reads it back to confirm
([command-path](../../docs/specs/command-path.md)). Every device tag carries
a `simulate:` generator ([ADR 0025](../../docs/decisions/0025-simulation-beside-the-source.md)).
