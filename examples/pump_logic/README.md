# Example: Pump Logic

Two pumps, duty and standby, in one project: tags, alarms, commands, and the
PLC program that runs them, in Structured Text. The pump is described once, as
a device type and a function block. **Status: `iron validate`
checks both sides against each other and `iron test --sim` executes the
program in simulated time. It has not run on a real PLC, and its addresses,
times, and limits are placeholders.**

```
config/                    what SCADA reads and may ask for; owns every address
config/types/pump.yaml     the pump's tags and alarm; config/tags/pumps.yaml lists the two pumps
plc/ps_plc/pump.st         FB_Pump: start, 3 s contactor feedback, 2 s overcurrent, latched fault
plc/ps_plc/station.st      the program: duty changes on each start, standby takes over on a fault
plc/ps_plc/task.st         the cycle time, 100 ms
test/sim/scenarios/        the behavior the logic must keep
```

```bash
iron validate examples/pump_logic
iron test --sim examples/pump_logic
```

Six scenarios cover both pumps. Change `T#3s` in `pump.st` to `T#30s` and a scenario fails; misspell a variable
in `station.st` and `iron validate` points at the line. How names match and
what a scenario does each cycle: [plc-logic](../../docs/specs/plc-logic.md).
The PLC and hard-wired circuits protect the motor; a passing scenario does not.
