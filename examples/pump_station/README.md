# Example: Pump Station

A small, generic pump station: one storage tank, one duty pump, one
controller on Modbus TCP — what `iron new --template pump_station`
scaffolds (configuration and scenario, byte for byte). **Status: `iron
validate` accepts it, `iron test --sim` runs its scenario, and `iron dev`
shows every tag live on the simulator; it has not been run against real
devices.** Addresses and limits are placeholders to replace with the site's
own register map.

```
config/
  tags/station.yaml       tank level (4 alarms) · discharge pressure · flow
  tags/pump_1.yaml        running · fault (trip alarm)
  commands/pump_1.yaml    pump_1.run — start/stop, confirmed, 10 s cooldown, feedback pump_1.running
  connections.yaml        the controller
test/sim/scenarios/
  tank_draining.yaml      level falls, the pump trips, both recover
```

The controller owns the interlocks (dry-run, overload); IRON's command asks
it to run the pump and `pump_1.running` confirms it
([command-path](../../docs/specs/command-path.md)). Every device tag carries
a `simulate:` generator ([ADR 0025](../../docs/decisions/0025-simulation-beside-the-source.md)).
