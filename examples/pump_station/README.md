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
  types/pump.yaml         a pump: running · fault (trip alarm) · motor current · the run command
                          (start/stop, confirmed, one start per 10 s, feedback running);
                          the screen each pump gets
  tags/pumps.yaml         pump_1, one line; a second pump is a second line
  connections.yaml        the controller
  dashboards/             the station on one screen, the pump's screen one line of it
  mimics/                 the process picture on it
test/sim/scenarios/
  tank_draining.yaml      level falls, the pump trips, both recover
```

The controller owns the interlocks (dry-run, overload); IRON's command asks
it to run the pump and `pump_1.running` confirms it
([command-path](../../docs/specs/command-path.md)). Every device tag carries
a `simulate:` generator ([ADR 0025](../../docs/decisions/0025-simulation-beside-the-source.md)).

Under `iron dev` the tags move as one process
([ADR 0042](../../docs/decisions/0042-process-simulation.md)): start the pump
and flow ramps to about 120 m³/h, pressure and motor current follow, and the
tank level falls; a minute and a half later the level alarms fire and the
trip alarm with them; stop it and the level recovers.
