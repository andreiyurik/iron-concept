---
status: draft
type: guide
---

# Alarms and Commands

At the end of this page your station warns the person on shift about a high
flow, and that person can move a valve from the screen and see whether it
obeyed.

> **An alarm only tells. A command only asks.** Neither protects the equipment.
> What must stop a pump or close a valve in time stays in the PLC and in
> hardware: a motor relay, a float switch, an emergency stop. IRON has never run
> on a real PLC; this page was run on the simulator, and its failures on a
> program that pretends to be a PLC.

You need the `my_station` project from [Your first project](first-project.md). Open
two terminals and type `cd ~/iron-projects/my_station` in both. Run `iron dev` in the
first, open <http://127.0.0.1:4000>, and type the commands of this page in the second.

## 1. Add an alarm

The simulated pump gives 120 m³/h. Say that more than 100 means a broken pipe:

```bash
iron generate alarm station.flow.high --limit 100 --priority 2 --message "Flow high: a pipe may be broken. Stop the pump, look at the outlet"
```

It answers `✅ alarm station.flow.high added to config/tags/station.yaml`. The name sets the direction: `high`
and `high_high` alarm at the limit or above, `low` and `low_low` at the limit or
below. Priority 1 is the most urgent, 4 the least. The message is all the person
sees at night: say what happened **and what to do**.

## 2. See it, acknowledge it, clear it

1. Open **Pump station**, press **Start…**, then **Confirm**. Open **Alarms**: after
   about 15 seconds your message is in the list, *Active, unacknowledged*. The bar at
   the top has room for one alarm only and may show the tank alarm that you moved to
   45 % in the first guide.
2. Press **Acknowledge** in its row. It means "I have seen it", and nothing more: the
   pump still runs. The state is *Active, acknowledged*.
3. Go back and press **Stop…**, then **Confirm**. The flow falls and the alarm
   leaves the list.

If you wait more than a minute, the pump nearly empties the tank, and the template's
own alarms appear, the most urgent one red. They are right: stop the pump.

An alarm that clears before anyone acknowledged it stays in the list as
*Returned to normal, unacknowledged*, so the next shift knows that it happened.

**A silent PLC raises an alarm by itself.** You do not write it: IRON has one for
every connection. The values of that PLC turn `BAD`, and its other alarms stay as
they were.

## 3. Stop it chattering

A flow that swings between 99 and 101 would raise this alarm again and again,
and people stop reading such alarms. Two fields prevent it:

```bash
iron edit set station.flow.alarms.high.on_delay 5s
iron edit set station.flow.alarms.high.deadband 5
```

`on_delay`: the flow must stay high for 5 seconds first. `deadband`: the alarm
clears only below 95, which is 100 minus 5. Prove both with a test, a file that
plays a flow and says what the alarm must do. Create
`test/sim/scenarios/flow_high.yaml`:

```yaml
name: flow_high
timeline:
  - { t: 0s, set: { station.flow: 90 } }
  - { t: 10s, set: { station.flow: 101 } }
  - { t: 12s, set: { station.flow: 99 } }
  - { t: 20s, set: { station.flow: 101 } }
  - { t: 30s, set: { station.flow: 97 } }
  - { t: 40s, set: { station.flow: 94 } }
assertions:
  - { at: 19s, expect: { station.flow.high: normal } }   # 2 seconds were too short
  - { at: 26s, expect: { station.flow.high: active } }
  - { at: 35s, expect: { station.flow.high: active } }   # 97 is not low enough
  - { at: 41s, expect: { station.flow.high: normal } }
```

`iron test --sim` answers `✅ flow_high`, `✅ tank_draining`, `2 passed`.

## 4. Add a command

A valve needs two entries: a tag that reads its position, and a command that
asks for a new one. The addresses are examples; yours come from the PLC program.
`float32` is a number with a decimal point.

```bash
iron generate tag station.inlet_position --source modbus://ps_plc/input/0x0006 --type float32 --unit "%" --range "[0, 100]" --simulate "step:100:100:0s"
iron generate command station.inlet_valve --target modbus://ps_plc/holding/0x0000 --type float32 --unit "%" --limits "[0, 100]" --feedback-tag station.inlet_position --feedback-timeout 20s
```

The first command only adds a reading, so it is written at once. The second can move
equipment, so IRON shows the new lines and asks first:

```text
...
1 change can move equipment: station.inlet_valve
in /home/you/iron-projects/my_station
Type 4003 to write this change, anything else to leave it:
```

Read the change, type the number **you** see, and press Enter. The number is new each
time, so that nobody accepts such a change without looking.

Among the new lines is `requires_confirm: false`. IRON's screens ask a person to confirm
every command all the same; `false` means the server does not insist on it, so a rule can
send it too, as in section 7.

`--simulate` says how the value moves under `iron dev`. `step:60:10:20s` is 60 at first
and 10 after 20 seconds; `sine:20:80:60s` swings between 20 and 80 once a minute. Here
the valve starts open at 100 %, and a command moves it. All of them:
[simulator](../specs/protocol-drivers.md#simulator-addressing).

`--limits`: IRON refuses anything outside. `--feedback-tag`: the measured value
that proves the valve moved. `--feedback-timeout`: how long it may take; use
more than the valve's real travel time. Every field:
[command definition](../specs/command-path.md#command-definition).

## 5. Put it on a screen

Add two lines at the end of `config/dashboards/pump_station.yaml`, then save:

```yaml
  - { type: setpoint, command: station.inlet_valve, title: Inlet valve, width: third }
  - { type: command_button, command: station.inlet_valve, title: Inlet valve buttons, width: third, buttons: [{ value: 0, label: Close }, { value: 100, label: Open }] }
```

At the bottom of **Pump station** there is now a field and two buttons. Type
`40`, press **Send…**, then **Confirm**. The card goes from *Written* to
*Confirmed*, and **Now** moves to 40 %.

## 6. When a command does not succeed

Type `150` and press **Send…**. Nothing is sent: the card says *Enter a value from 0 %
to 100 %*. Other failures come later. The card then says what happened and why, and a
person on shift must tell these cases apart:

| The card says | What happened | What to do |
|---|---|---|
| **Rejected**: nothing was written | IRON did not send it, for example because it came too soon after the last start | Read the reason, correct it or wait, and send again |
| **Failed**: there was no connection to the device | The PLC does not answer. Nothing was sent | Operate locally; call whoever looks after the PLC |
| **Failed**: the equipment did not reach the new value in time | The PLC **took** the value, but the equipment did not follow. It may still move | Go and look: a stuck valve, local mode, a dead sensor |
| **Outcome unknown**, or no answer came | The answer was lost. The PLC may or may not have the value | Look at the equipment **before** you send anything again |
| Any card with the words *check the equipment* | IRON cannot say what the equipment did, even when the card says **Rejected** | The same: look first |

IRON never repeats a command that has ended, not even after a restart. A rule, the next
section, may send a new one.
**Commands** lists every one, with its result and who sent it.

A *cooldown* is the shortest time between two starts; it protects the motor. The
template's pump has 10 seconds. **Stop…** is never held back by it.

## 7. Let a rule do it, and take over by hand

A *rule* sends a command when a condition becomes true, as an operator would.
Close the valve when the tank is nearly full. IRON asks what protects the
equipment if the rule is wrong, so name that first. The rule below closes the valve
(`--value 0`) above 80 %, and **opens it again by itself** (`--release 100`) when the
level is under 70 %. Both commands ask for a number again:

```bash
iron edit add station.inlet_valve.protection "Overflow pipe at the top of the tank"
iron generate rule station.inlet_valve.tank_full --when "station.tank_level > 80" --until "station.tank_level < 70" --value 0 --release 100
```

Stop `iron dev` with Ctrl-C and start it with a tank that jumps to 90 %:

```bash
iron dev --set "station.tank_level=step:50:90:15s"
```

With this tank the level stays at 90, so you see only the closing. The valve card shows **AUTO**, and after 15 seconds the valve closes. On the card
**Inlet valve** press **Take manual**: it shows **MANUAL**, the rule sends nothing, and you still can.
**Resume automation** gives it back. That sends nothing by itself: the rule acts at
its next change.

The rule needs a good value. If the level sensor fails, the rule does nothing and the
valve stays as it is, so a rule never replaces the overflow pipe. After a restart of the
server a rule whose condition is still true sends its command again.

`iron review` shows what you changed since the last commit: what can move equipment, and
the alarms. Read it, then save:

```bash
git add --all
git commit --quiet --message "Flow alarm, inlet valve, and its rule"
```

Next: [PLC logic](plc-logic.md), or
[alarms on your phone](telegram-notifications.md).
