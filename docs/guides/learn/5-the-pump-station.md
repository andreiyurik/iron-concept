---
status: draft
type: guide
---

# Lesson 5. The Pump Station

At the end you have a station with two pumps, a screen with alarms, and a file for
CODESYS. This time you read a finished program and change it.

## 1. Get the station

The program is an example in IRON's repository, the folder `iron-concept`. If you
installed IRON from source, you have it: skip the `git clone` line and use your path in
the `cp` line.

```bash
cd ~/iron-projects
git clone https://github.com/andreiyurik/iron-concept.git
cp -r iron-concept/examples/pump_logic two_pumps && cd two_pumps && git init --quiet
iron test --sim
```

```text
✅ both_failed_stop
✅ duty_rotates
✅ held_reset_keeps_fault
✅ no_feedback_starts_standby
✅ overcurrent_latches
✅ standby_overcurrent_returns_duty
6 passed
```

## 2. Read it

One pump works, the *duty* pump. The other waits, the *standby* pump.

- `plc/ps_plc/pump.st` is a *function block*, `FB_Pump`: a piece of program with its own
  memory. You know everything in it from lesson 4.
- `plc/ps_plc/station.st` uses the block twice, as `pump_1` and `pump_2`, each with its own
  timers and fault. `pump_1(request := …, reset := …)` runs the block once with these
  inputs, as you did with `TON`. `pump_1.fault` reads its answer.
- `duty_is_pump_2` in that file says who is on duty. It changes at each start of the
  station, which shares the wear, and on a fault. `BOOL := TRUE` is its first value: the
  first start turns it to false, so pump 1 goes first.
- `config/types/pump.yaml` describes the tags and the alarm of a pump once;
  `config/tags/pumps.yaml` makes two pumps of it.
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
The card says *Confirmed* and pump 1 is *Running*. 30 seconds after you started `iron dev`
the alarm *Pump 1 tripped: no contactor feedback or motor overcurrent* appears.

In a real station **Reset…** clears a fault. Here the alarm stays, because `--set` holds
the fault. **Release…** lets the button go again; without it the next
reset does nothing, because the program waits for a change. In a real station a reset
while *Start* is still on can start a pump from far away: look first who is there.

Pump 1 still says *Running*, and pump 2 does not take over: **the screen does not run your
program**, it shows simulated values. The test proves the takeover. Stop with Ctrl-C.

## 4. Take it to CODESYS

*CODESYS* is a tool in which engineers build programs for many brands of PLC.

Run `iron plc export`. It answers:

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
   power cut, and a reset that starts no pump. Take the times and limits from your motor
   and pump; these are examples.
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
`--state true` in place of `--limit`, and as always a `--priority` and a `--message`. The
PLC program does not change. You are done when
the answer is `7 passed`.

## Next

- Read a real sensor: [Connect a device](../connect-a-device.md).
- Use a finished pump in your own project: [Packages](../packages.md).
- Did a lesson stop you, or did you open the file in CODESYS?
  [Tell us](https://github.com/andreiyurik/iron-concept/issues).
