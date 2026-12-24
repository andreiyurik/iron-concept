---
status: draft
type: guide
---

# Lesson 4. Protection

At the end the pump stops by itself when something is wrong, and stays stopped until a
person has looked. You need the project `sump_site` of [lesson 3](3-a-pit-and-a-pump.md).

## 1. Two things that go wrong

- **The motor does not start.** The program switches a *contactor*, a big electric
  switch, and the contactor switches the motor. A small extra contact reports whether it
  closed. This is its *feedback*.
- **The pit is empty and the pump runs.** This is a *dry run*, and it destroys the pump.
  The level sensor cannot warn you when the sensor itself is stuck. So a second sensor,
  a float switch, says only "there is water".

```bash
cd ~/iron-projects/sump_site
iron generate tag sump.contactor_closed --source modbus://ps_plc/discrete/1 --type bool --simulate "calc:sump.pump"
iron generate tag sump.wet --source modbus://ps_plc/discrete/2 --type bool --simulate "calc:sump.level > 5"
iron generate tag sump.reset --source modbus://ps_plc/discrete/3 --type bool --simulate "step:false:false:0s"
iron generate tag sump.fault --source modbus://ps_plc/discrete/4 --type bool
```

`calc` computes a simulated value from others: the healthy contactor follows the pump.
`sump.reset` is a button on the cabinet beside the pump.

As in lesson 2, the answers name what the program still lacks. Give it the new names. In `plc/ps_plc/sump.st` replace everything above the first
`IF` with:

```iecst
PROGRAM Sump
VAR_INPUT
  sump_level : REAL;
  sump_contactor_closed : BOOL;
  sump_wet : BOOL;
  sump_reset : BOOL;
END_VAR
VAR_OUTPUT
  sump_pump : BOOL;
  sump_fault : BOOL;
END_VAR
VAR
  wanted : BOOL;
  no_feedback : TON;
  dry_run : TON;
  reset_pressed : R_TRIG;
END_VAR
```

and add `sump_fault := FALSE;` above `END_PROGRAM`: nothing is protected yet.

## 2. Say what must happen

`test/sim/scenarios/dry_run.yaml`: the level sensor is stuck at 85, and at 5 s the water
is gone.

```yaml
name: dry_run
timeline:
  - { t: 0s, set: { sump.level: 85 } }
  - { t: 5s, set: { sump.wet: false } }
  - { t: 20s, set: { sump.wet: true } }
  - { t: 30s, set: { sump.reset: true } }
assertions:
  - { at: 6s, expect: { sump.pump: true, sump.fault: false } }
  - { at: 8s, expect: { sump.pump: false, sump.fault: true } }
  - { at: 25s, expect: { sump.pump: false, sump.fault: true } }
  - { at: 31s, expect: { sump.pump: true, sump.fault: false } }
```

`test/sim/scenarios/no_feedback.yaml`: the contactor never closes.

```yaml
name: no_feedback
timeline:
  - { t: 0s, set: { sump.level: 85, sump.contactor_closed: false } }
assertions:
  - { at: 2s, expect: { sump.pump: true, sump.fault: false } }
  - { at: 4s, expect: { sump.pump: false, sump.fault: true } }
```

```bash
iron test --sim
```

```text
❌ dry_run
   at 8s: expected sump.pump false, got true
   at 8s: expected sump.fault true, got false
   at 25s: expected sump.pump false, got true
   at 25s: expected sump.fault true, got false
✅ heavy_rain
❌ no_feedback
   at 4s: expected sump.pump false, got true
   at 4s: expected sump.fault true, got false
✅ pit_by_itself
✅ pump_cycle
3 passed, 2 failed
```

The pump runs dry, and nobody stops it. `heavy_rain` is the exercise of lesson 3.

## 3. Protect the pump

Replace everything from the first `IF` down to the line above `END_PROGRAM`:

```iecst
  IF sump_level > 80.0 THEN
    wanted := TRUE;
  ELSIF sump_level < 30.0 THEN
    wanted := FALSE;
  END_IF;

  no_feedback(IN := sump_pump AND NOT sump_contactor_closed, PT := T#3s);
  dry_run(IN := sump_pump AND NOT sump_wet, PT := T#2s);
  reset_pressed(CLK := sump_reset);
  IF no_feedback.Q OR dry_run.Q THEN
    sump_fault := TRUE;
  ELSIF reset_pressed.Q THEN
    sump_fault := FALSE;
  END_IF;

  sump_pump := wanted AND NOT sump_fault;
```

`iron test --sim` now answers `5 passed`.

- `wanted` is the old program: what the level asks for. The last line lets the pump run
  only without a fault.
- The timers wait 3 and 2 seconds, because a contactor needs a moment and a float
  switch moves with the waves.
- The fault is *latched*: once true, it stays true until the reset. A power cut or a
  restart of the PLC forgets it, and the pump may then start by itself. A real program
  keeps the fault in memory that survives (`RETAIN`) and waits for a person to start.
- `R_TRIG` is true for one cycle: the one in which its input changes from false to true.
  A reset button that is stuck cannot clear the next fault.

Look at 31 s in `dry_run`: after the reset the pump starts **at once**, because the level
is still high. That keeps the lesson short, and it is wrong for a real machine: there a
reset only clears the fault, and the pump waits for a new start command.

**Before anyone touches a pump, switch off its power and lock the switch.** A stop by
the program is not enough.

## 4. Break it

Replace `ELSIF reset_pressed.Q THEN` with `ELSE`, so that a fault clears itself.
`iron test --sim` answers `3 passed, 2 failed`, with the lines of step 2: the dry pump stops
for a moment and starts again, over and over, until it is broken. Put the line back.

## 5. Why here, and not in SCADA

*SCADA* is the program on a server that shows the plant to people, records it, and
passes on their commands. It reads this PLC over a network. The network breaks, the
server restarts, and the pump runs on. The PLC decides beside the pump, in every cycle.

The PLC can fail too. So the last protection is hardware that needs no program:
a motor relay that opens on too much current, a float switch wired into the contactor's
circuit, an emergency stop. SCADA only tells people that the protection has acted.

## Exercise

A blocked pump draws too much current. Stop it when `sump.motor_current` is above 12 A
for 2 seconds. The tag:

```bash
iron generate tag sump.motor_current --source modbus://ps_plc/input/2 --type float32 --unit A --range "[0, 40]" --simulate "calc:if(sump.contactor_closed, 8, 0)"
```

Its variable is `sump_motor_current : REAL;` in `VAR_INPUT`. The test, `test/sim/scenarios/overcurrent.yaml`:

```yaml
name: overcurrent
timeline:
  - { t: 0s, set: { sump.level: 85 } }
  - { t: 5s, set: { sump.motor_current: 18 } }
assertions:
  - { at: 6s, expect: { sump.pump: true } }
  - { at: 8s, expect: { sump.pump: false, sump.fault: true } }
```

It fails at 8 s until you add the protection; then the answer is `6 passed`. Compare
your program with a [finished block](../../../examples/protected_pump/plc/protected_pump.st) that has all three
protections and does not start again after a reset.

Next: [The pump station](5-the-pump-station.md).
