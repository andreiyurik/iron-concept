---
status: draft
type: guide
---

# Lesson 5. The Pump Station

At the end you have a station with two pumps, a screen with alarms, and a file for
CODESYS. This time you read a finished program and change it, which is most of the
work in real life.

## 1. Get the station

The program is an example in IRON's repository. If you installed IRON from source, you
have the folder `iron-concept` already; use its path in the `cp` line.

```bash
cd ~/iron-projects
git clone https://github.com/andreiyurik/iron-concept.git
cp -r iron-concept/examples/pump_logic two_pumps
cd two_pumps
iron validate
iron test --sim
```

```text
✅ 11 tags, 2 commands — valid
✅ both_failed_stop
✅ duty_rotates
✅ held_reset_keeps_fault
✅ no_feedback_starts_standby
✅ overcurrent_latches
✅ standby_overcurrent_returns_duty
6 passed
```

## 2. Read it

One pump works, the *duty* pump. The other waits, the *standby* pump. Three files:

- `plc/ps_plc/pump.st` is a *function block*, `FB_Pump`: a piece of program with its own
  memory. You know everything in it from lesson 4.
- `plc/ps_plc/station.st` uses the block twice, as `pump_1` and `pump_2`. Each has its own
  timers and its own fault. The rest decides who is on duty: the pumps change places at
  each start of the station, which shares the wear if it is stopped now and then, and a
  fault gives the duty to the other one.
- `config/commands/station.yaml` has two *commands*, what a person may ask for from the
  screen: `station.run` and `station.reset`. For the program they are inputs, like buttons.

Now break the station. In `station.st`, under `IF pump_1.fault THEN`, change `TRUE` to
`FALSE`, and run `iron test --sim`:

```text
❌ both_failed_stop
...
❌ no_feedback_starts_standby
   at 4.5s: expected pump_2.running true, got false
...
2 passed, 4 failed
```

Pump 1 fails and nobody takes over. Write `TRUE` again.

## 3. Put a screen on top

Make the folder with `mkdir -p config/dashboards`, and create
`config/dashboards/both_pumps.yaml`:

```yaml
title: Both pumps
widgets:
  - { type: command_button, command: station.run, title: Station, width: half, buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
  - { type: command_button, command: station.reset, title: Faults, width: half, buttons: [{ value: true, label: Reset }, { value: false, label: Release }] }
  - { type: status, tag: pump_1.running, title: Pump 1, width: half, when_true: Running, when_false: Stopped }
  - { type: status, tag: pump_2.running, title: Pump 2, width: half, when_true: Running, when_false: Stopped }
  - { type: alarm_panel }
```

Start it with a pump 1 that fails after 30 seconds:

```bash
iron dev --set "pump_1.fault=step:false:true:30s"
```

Open <http://127.0.0.1:4000>, choose **Both pumps**, press **Start…**, then **Confirm**.
The card says *Confirmed* and pump 1 is *Running*. After 30 seconds the alarm *Pump 1 tripped:
no contactor feedback or motor overcurrent* appears.

**Reset…** clears a fault, and **Release…** lets the button go again; without it the next
reset does nothing, because the program waits for a change. In a real station a reset
while *Start* is still on can start a pump from far away: look first who is there.

Pump 1 still says *Running*, and pump 2 does not take over. **The screen does not run your
program**; it shows simulated values, so that you can try the buttons and the alarms. That
pump 2 takes over is proven by the test, not here. Stop with Ctrl-C.

## 4. Take it to CODESYS

*CODESYS* is a tool in which engineers build programs for many brands of PLC.

```bash
iron plc export
```

```text
✅ ps_plc.xml: the program of ps_plc as PLCopen XML
Map these variables to the PLC's registers in the PLC tool; IRON reads and writes the addresses:
  station_reset            BOOL  modbus://ps_plc/coil/0x0001  command station.reset, the program reads it
  station_run              BOOL  modbus://ps_plc/coil/0x0000  command station.run, the program reads it
...
Task main_task: calls Station every 100 ms, priority 1. Check it after the import.
In CODESYS: select Application, then Project > Import PLCopenXML > ps_plc.xml
```

IRON's part ends here. Still to be done by you, in CODESYS:

1. Make a project for your PLC, import the file, and check the task.
2. Connect each variable of the list to a real input, output, or register.
3. Build it. Another compiler may refuse what this one accepted.
4. Add what this example lacks: protection against a dry run, a fault that survives a
   power cut, and a reset that starts no pump. The times and limits here are examples; yours come from the motor and
   the pump.
5. Download it together with a person who is qualified for that machine. Test first with
   lamps in place of the motors, then every protection at the machine, with the motor
   relay and the emergency stop working before anything else.

Each step in detail, and the way back into Git: [Working in CODESYS](../codesys.md).

## Exercise

When both pumps have failed, one message must say so. Create
`test/sim/scenarios/no_pump_left.yaml`:

```yaml
name: no_pump_left
timeline:
  - { t: 0s, set: { pump_1.contactor_closed: false, pump_2.contactor_closed: false } }
  - { t: 1s, command: { station.run: true } }
assertions:
  - { at: 6s, expect: { station.no_pump.trip: normal } }
  - { at: 8s, expect: { station.no_pump.trip: active } }
```

You need a tag that is computed from two others and an alarm on it. The tag has
`--derived "pump_1.fault && pump_2.fault"` in place of `--source`; the alarm has
`--state true` in place of `--limit`. The PLC program does not change. You are done when
the answer is `7 passed`.

## Next

- Read a real sensor: [Connect a device](../connect-a-device.md).
- Use a finished pump in your own project: [Packages](../packages.md).
- Did a lesson stop you, or did you open the file in CODESYS?
  [Tell us](https://github.com/andreiyurik/iron-concept/issues).
