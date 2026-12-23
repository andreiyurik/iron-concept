---
status: draft
type: guide
---

# A Pump, and Ten More

At the end of this page you have described a pump once and created eleven of
them, one line each, with their own screen.

You need the `iron` program ([install](first-project.md#1-install)). Every
command here was run with the simulator; the PLC address is an example.

A *device type* is a file that describes one kind of equipment: its values,
alarms, and commands. An *instance* is one real machine of that type.

## 1. Take a ready pump

```bash
cd ~/iron-projects
iron new water
cd water
rm config/tags/site.yaml
iron generate connection ps_plc --host 192.168.60.10
iron generate type pump --starter centrifugal_pump
iron explain pump
```

```text
...
pump  device type
description Centrifugal pump on a direct-on-line motor, with discharge pressure and dry-run alarm
param       base: integer, required — First address of the pump's block; the offsets below are this file's convention
param       plc: text, required — Connection of the controller, from config/connections.yaml
param       rated_current: number, required — Motor nameplate current, A
param       rated_pressure: number, required — Discharge pressure at the duty point, bar
tags        running, fault, current, discharge_pressure
commands    run
...
```

The `rm` line removes the sample value of a new project. A warning that no
instance uses the type is expected: that is step 2. The file is
`config/types/pump.yaml`, and it is yours to change. `param` is what differs from
pump to pump, and every instance must give it. Here `base` is the first address of
the pump's block in the PLC.

There are six starters: `motor`, `centrifugal_pump`, `valve_onoff`,
`control_valve`, `tank`, and `greenhouse_zone`. Their addresses are a
convention, not your PLC's: set them in the type file before you connect one.

## 2. Create the first pump

```bash
iron generate instance pump_1 --type pump --params "plc: ps_plc, base: 0x0100, rated_current: 12.0, rated_pressure: 4.0"
```

```text
...
✅ 4 tags, 1 command — valid
⚠️  2 changes can move equipment:
  command pump_1.run added  config/types/pump.yaml:59
    target: modbus://ps_plc/coil/0x0100 · type: bool
...
Type 6578 to write this change, anything else to leave it: 6578
✅ instance pump_1 added to config/tags/instances.yaml
```

This change brings a command that can start a motor, so IRON shows it and waits: read
it, type the number **you** see, and press Enter. One line gave four tags, their
alarms, and one command. A *coil* is a register that is only on or off. *Cooldown* is
the shortest time between two starts.

## 3. Add ten more

Open `config/tags/instances.yaml` and replace its content with one line per pump.
In this PLC each pump has a block of 16 addresses (`0x10`):

```yaml
instances:
  pump_1: { type: pump, plc: ps_plc, base: 0x0100, rated_current: 12.0, rated_pressure: 4.0 }
  pump_2: { type: pump, plc: ps_plc, base: 0x0110, rated_current: 12.0, rated_pressure: 4.0 }
  pump_3: { type: pump, plc: ps_plc, base: 0x0120, rated_current: 12.0, rated_pressure: 4.0 }
  pump_4: { type: pump, plc: ps_plc, base: 0x0130, rated_current: 12.0, rated_pressure: 4.0 }
  pump_5: { type: pump, plc: ps_plc, base: 0x0140, rated_current: 12.0, rated_pressure: 4.0 }
  pump_6: { type: pump, plc: ps_plc, base: 0x0150, rated_current: 12.0, rated_pressure: 4.0 }
  pump_7: { type: pump, plc: ps_plc, base: 0x0160, rated_current: 12.0, rated_pressure: 4.0 }
  pump_8: { type: pump, plc: ps_plc, base: 0x0170, rated_current: 12.0, rated_pressure: 4.0 }
  pump_9: { type: pump, plc: ps_plc, base: 0x0180, rated_current: 12.0, rated_pressure: 4.0 }
  pump_10: { type: pump, plc: ps_plc, base: 0x0190, rated_current: 12.0, rated_pressure: 4.0 }
  pump_11: { type: pump, plc: ps_plc, base: 0x0190, rated_current: 12.0, rated_pressure: 4.0 }
```

```bash
iron validate
```

```text
⚠️  config/tags/instances.yaml:12:3  instances.pump_11
   'pump_11' reads and writes the same addresses as 'pump_10', so it shows that device's values as its own  [IRON-W101 · REQ-TYP-028]
   hint: Give it the connection or the address of its own device, or remove one of the two.
✅ 44 tags, 11 commands — valid, 1 warning
```

A copied line kept its old address, and IRON found it. Give `pump_11` its own:

```yaml
  pump_11: { type: pump, plc: ps_plc, base: 0x01A0, rated_current: 12.0, rated_pressure: 4.0 }
```

## 4. One pump is different

Pump 3 has an older motor, and its current alarm must come earlier. Change that
pump alone; this is an *override*:

```bash
iron edit set pump_3.current.alarms.high.limit 12.5
iron explain pump_3
```

```text
...
pump_3  instance of pump
params      base = 0x0120, plc = ps_plc, rated_current = 12.0, rated_pressure = 4.0
overrides   tags.current.alarms.high.limit
...
```

To change all eleven, edit `config/types/pump.yaml`. To see everything one line
stands for, run `iron explain --effective pump_3`.

## 5. Give them a screen

Add this at the end of `config/types/pump.yaml`. `{instance}` becomes the name of each
pump:

```yaml
dashboard:
  title: "{instance}"
  widgets:
    - { type: status, tag: "{instance}.running", when_true: Running, when_false: Stopped }
    - { type: status, tag: "{instance}.fault", when_true: Tripped, when_false: Healthy }
    - { type: numeric, tag: "{instance}.current" }
    - { type: command_button, command: "{instance}.run", buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
    - { type: trend, tags: ["{instance}.current", "{instance}.discharge_pressure"], width: full }
```

Then make one screen for the whole station. Create the folder with
`mkdir -p config/dashboards`, and in it the file `config/dashboards/station.yaml`:

```yaml
title: Station
widgets:
  - { type: alarm_panel, areas: [pump_1, pump_2, pump_3] }
  - { type: faceplate, area: pump_1 }
  - { type: faceplate, area: pump_2 }
  - { type: trend, tags: [pump_1.current, pump_2.current, pump_3.current], width: full }
```

`alarm_panel` shows the alarms of the areas you name, or of the whole site if you name
none. The name of the file matters: `station` is no area here, so the screen is a new
entry under **Dashboards**. A file named like an area, `pump_1.yaml`, replaces the
screen of that area.

Run `iron dev` and open <http://127.0.0.1:4000>. Every pump has the same screen
under **Areas**, and **Station** shows two of them side by side. After ten seconds
the simulated pumps start, and no alarm appears: "motor current low" waits ten
seconds for the current to rise. All widgets:
[dashboards](../specs/visual-system.md#custom-dashboards).

Stop it with Ctrl-C, and save your work:

```bash
git add --all
git commit --quiet --message "Eleven pumps with a screen"
```

## Or install a pump someone else has made

A *package* is a device type from another repository, with its screen, its PLC
logic, and its tests: [Packages](packages.md).

Next: [Alarms and commands](alarms-and-commands.md).
