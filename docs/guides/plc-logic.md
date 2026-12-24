---
status: draft
type: guide
---

# PLC Logic, Tested before the PLC

At the end of this page you have a small PLC program beside its tags, a test
that proves it, and a file to import into CODESYS.

A *PLC* is the small computer that controls a machine, and *Structured Text* (ST)
is its text language (IEC 61131-3). A PLC runs the whole program again and again,
for example every 100 ms: it reads the inputs, computes, and sets the outputs. One
such round is a *cycle*.

> **IRON does not run your PLC.** It checks the program and simulates it. The
> program has never run on a real PLC that way, and nobody has opened the
> exported file in CODESYS yet. A passed test proves the logic, not the wiring,
> the timing, or the protection: test those on site.

You need the `iron` program ([install](first-project.md#1-install)). If you know
ST: names bind by `area.tag` → `area_tag`, and [step 3](#3-test-it) is the new part.

## 1. Describe the signals

A pit fills with water and a pump empties it. The PLC reads the level and
switches the pump:

```bash
cd ~/iron-projects
iron new sump_site
cd sump_site
rm config/tags/site.yaml
iron generate connection ps_plc --host 192.168.60.10
iron generate tag sump.level --source modbus://ps_plc/input/0 --type float32 --unit "%" --range "[0, 100]"
iron generate tag sump.pump --source modbus://ps_plc/discrete/0 --type bool
```

The `rm` line removes the sample value of a new project. A *tag* is one named value,
here `sump.level`. The last answer ends with `✅ 2 tags, 0 commands — valid`.

## 2. Write the program

Make a folder named after the connection: `mkdir -p plc/ps_plc`. It gets two files.
The first, `plc/ps_plc/sump.st`, starts the pump above 80 % and stops it below 30 %:

```iecst
PROGRAM Sump
VAR_INPUT
  sump_level : REAL;
END_VAR
VAR_OUTPUT
  sump_pump : BOOL;
END_VAR
  IF sump_level > 80.0 THEN
    sump_pump := TRUE;
  ELSIF sump_level < 30.0 THEN
    sump_pump := FALSE;
  END_IF;
END_PROGRAM
```

- `VAR_INPUT` is what the program reads, `VAR_OUTPUT` what it computes. The tag
  `sump.level` is the variable `sump_level`: the dot becomes `_`.
- `REAL` is a number with a decimal point, `BOOL` is true or false.
- `:=` means "becomes". Between 30 and 80 no line applies, so the pump stays as
  it was. That keeps it from starting and stopping all the time.

The second, `plc/ps_plc/task.st`, says how often the program runs:

```iecst
CONFIGURATION sump_plc
  RESOURCE cpu ON PLC
    TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);
    PROGRAM sump WITH main_task : Sump;
  END_RESOURCE
END_CONFIGURATION
```

Now `iron validate` compiles the program and compares it with the tags. The answer is
again `✅ 2 tags, 0 commands — valid`. Had you typed
`sump_leval`, it would be:

```text
❌ plc/ps_plc/sump.st:8:6
   Variable not defined before used (variable=sump_leval, did you mean=sump_level): Undefined variable  [IRON-E150 · REQ-PLC-003]
...
```

## 3. Test it

A *scenario* sets the level at given seconds and says what the pump must do. Make
its folder with `mkdir -p test/sim/scenarios`, and in it the file
`test/sim/scenarios/pump_cycle.yaml`:

```yaml
name: pump_cycle
timeline:
  - { t: 0s, set: { sump.level: 50 } }
  - { t: 10s, set: { sump.level: 85 } }
  - { t: 20s, set: { sump.level: 50 } }
  - { t: 30s, set: { sump.level: 25 } }
assertions:
  - { at: 5s, expect: { sump.pump: false } }
  - { at: 15s, expect: { sump.pump: true } }
  - { at: 25s, expect: { sump.pump: true } }
  - { at: 35s, expect: { sump.pump: false } }
```

```bash
iron test --sim
```

```text
✅ pump_cycle
1 passed
```

The time is computed, so 35 seconds of the plant take a moment. Only this test
executes the program: `iron dev` does not.

## 4. Break it

In `plc/ps_plc/sump.st` change `30.0` to `80.0`, an easy mistake, and test again:

```text
❌ pump_cycle
   at 25s: expected sump.pump true, got false
0 passed, 1 failed
```

`iron validate` finds nothing wrong, because this is correct ST. On site the pump
would start and stop again and again around 80 %, which wears out its motor. Write
30 again, and the test passes.

## 5. Take it to CODESYS

```bash
iron plc export
```

```text
✅ ps_plc.xml: the program of ps_plc as PLCopen XML
Map these variables to the PLC's registers in the PLC tool; IRON reads and writes the addresses:
  sump_level  REAL  modbus://ps_plc/input/0, 2 registers, high word first (ABCD)  tag sump.level, the program reads it
  sump_pump   BOOL  modbus://ps_plc/discrete/0  tag sump.pump, the program computes it
Task main_task: calls Sump every 100 ms, priority 1. Check it after the import.
In CODESYS: select Application, then Project > Import PLCopenXML > ps_plc.xml
```

The file is in the project folder. The command writes the same file again at any time, so
it does no harm in Git and need not be there. Mapping, building, and downloading stay yours, in CODESYS or TwinCAT. The steps,
the way back, and a program you already have:
[Working in CODESYS](codesys.md).

Save your work. `iron review` lists every later change of the program as one that can
move equipment:

```bash
git add --all
git commit --quiet --message "Sump pump logic with its test"
```

## Next

New to PLC programming? [Five lessons](learn/README.md) start with a blinking lamp and end
with a station of two pumps.

A real pump also needs a contactor check, a current limit, and a reset. See them
with their tests in the [two-pump example](../../examples/pump_logic/README.md),
or install a finished block: [Packages](packages.md).
