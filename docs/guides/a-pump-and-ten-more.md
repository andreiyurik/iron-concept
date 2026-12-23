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
iron new water
cd water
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

A warning that no instance uses the type is expected: that is step 2. The file is
`config/types/pump.yaml`, and it is yours to change. `param` is what
differs from pump to pump, and every instance must give it. Here `base` is the
first address of the pump's block in the PLC.

There are six starters: `motor`, `centrifugal_pump`, `valve_onoff`,
`control_valve`, `tank`, and `greenhouse_zone`. Their addresses are a
convention, not your PLC's: set them in the type file before you connect one.

## 2. Create the first pump

```bash
iron generate instance pump_1 --type pump --params "plc: ps_plc, base: 0x0100, rated_current: 12.0, rated_pressure: 4.0"
```

```text
✅ instance pump_1 added to config/tags/instances.yaml
✅ 5 tags, 1 command — valid
⚠️  2 changes can move equipment:
  command pump_1.run added  config/types/pump.yaml:59
    target: modbus://ps_plc/coil/0x0100 · type: bool
...
```

One line gave four tags, their alarms, and one command. IRON also lists what can
move equipment: here, a new command that can start a motor.

## 3. Add ten more

Open `config/tags/instances.yaml` and add a line per pump. In this PLC each pump
has a block of 16 addresses (`0x10`):

```yaml title="config/tags/instances.yaml"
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
✅ 45 tags, 11 commands — valid, 1 warning
```

A copied line kept its old address, and IRON found it. Give `pump_11` its own:

```diff title="config/tags/instances.yaml"
-  pump_11: { type: pump, plc: ps_plc, base: 0x0190, rated_current: 12.0, rated_pressure: 4.0 }
+  pump_11: { type: pump, plc: ps_plc, base: 0x01A0, rated_current: 12.0, rated_pressure: 4.0 }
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

Add a `dashboard:` section at the end of `config/types/pump.yaml`. `{instance}`
becomes the name of each pump:

```diff title="config/types/pump.yaml"
+
+dashboard:
+  title: "{instance}"
+  widgets:
+    - { type: status, tag: "{instance}.running", when_true: Running, when_false: Stopped }
+    - { type: status, tag: "{instance}.fault", when_true: Tripped, when_false: Healthy }
+    - { type: numeric, tag: "{instance}.current" }
+    - { type: command_button, command: "{instance}.run", buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
+    - { type: trend, tags: ["{instance}.current", "{instance}.discharge_pressure"], width: full }
```

Then make one screen for the whole station, `config/dashboards/station.yaml`:

```yaml title="config/dashboards/station.yaml"
title: Station
widgets:
  - { type: alarm_panel }
  - { type: faceplate, area: pump_1 }
  - { type: faceplate, area: pump_2 }
  - { type: trend, tags: [pump_1.current, pump_2.current, pump_3.current], width: full }
```

Run `iron dev` and open <http://127.0.0.1:4000>. Every pump has the same screen
under **Areas**, and **Station** shows two of them side by side. After ten seconds
the simulated pumps start, and each raises "motor current low" for a second or two:
the current is still rising. Open **Alarms** and press **Acknowledge all visible**
to clear the list. All widgets:
[dashboards](../specs/visual-system.md#custom-dashboards).

## Or install a pump someone else has made

A *package* is a device type from another repository, with its screen, its PLC
logic, and its tests: [Packages](packages.md).

Next: [Alarms and commands](alarms-and-commands.md).
