---
status: draft
type: guide
---

# Working in CODESYS with the Program in Git

You keep your PLC tool; Git keeps the program. IRON writes a PLCopen XML file
for CODESYS or TwinCAT and reads your changes back as a diff.

> **Not tried in a real CODESYS or TwinCAT yet.** The menu names below come
> from the vendors' documentation. Import into a copy of your project first, and
> [tell us](https://github.com/andreiyurik/iron-concept/issues) what happened.
> What is verified: [ADR 0061](../decisions/0061-the-codesys-exchange.md).

## Out

```bash
iron validate && iron test --sim
iron plc export
```

1. In CODESYS select **Application**, then **Project > Import PLCopenXML**, and
   pick the file.
2. Check the task: its interval, its priority, and that it calls the program.
   The export prints all three.
3. Map each variable to its register in the device's I/O mapping, or for OPC UA
   tick it in a symbol configuration. The export prints the list; the addresses
   must be the ones IRON reads. A `REAL` fills two registers, and the list says which
   word comes first. A PLC may lay them out the other way round, and then the number on
   the screen is wrong. To check, let the PLC hold 12.5 in that register and run
   `iron probe ps_plc --at input/0x0010 --expect 12.5` with your connection and address.
   It only reads, and it names the order to write as `?order=` in the tag's `source`.
4. Build, download, and test on site as usual. IRON never does this for you.

## Back

1. Once: **Tools > Options > PLCopenXML > Additionally export declarations as
   plain text**. Without it the comments in a changed declaration are lost.
2. Select **Application**, then **Project > Export PLCopenXML**, and save the
   file in the IRON project.
3. Read the diff, then take it:

```bash
iron plc import from_codesys.xml --dry-run
iron plc import from_codesys.xml           # asks before it writes: type the number it shows
iron test --sim
iron review
```

An import refuses what IRON cannot check or execute, such as ladder, methods,
or pointers, when the program needs it, and names what stays in the tool, such as libraries. Everything is
listed in [plc-logic.md](../specs/plc-logic.md#into-the-engineers-tool-and-back).

## A program that already exists

1. Add the PLC to `config/connections.yaml`, and its tags and commands to
   `config/`, with the addresses the PLC serves.
2. Export the whole application and import it with `--connection`:
   `iron plc import machine.xml --connection filler --dry-run`.
3. Give each tag its variable in `plc/filler/names.yaml`; `iron validate` names
   the ones that are missing:

```yaml
filler.valve_open: xValveQ
filler.start: xRemoteStart
```

A list of global variables is named after its file: `GVL` is `plc/filler/GVL.st`.
With `{attribute 'qualified_only'}` above it, write `GVL.count`, never `count`.

If the export has no task, write `plc/filler/task.st` first, as in
[the example](../../examples/pump_logic/plc/ps_plc/task.st).

IRON checks and executes one program written in Structured Text. A program
that needs a vendor library, methods, pointers, actions, or ladder is refused,
with each reason at its line. Blocks that no task uses are left out and named.
Expect to change something first: none of the eight public exports we tried
imports untouched ([what blocked them](../decisions/0062-bringing-in-an-existing-program.md)).

Check how your PLC counts addresses. When a program has neighbours such as `%MW0`
and `%MW1`, IRON assumes words (`%MW1` is bytes 2 and 3) and warns once. If your
tool counts bytes (`%MW1` is bytes 1 and 2), those variables overwrite each other
in the PLC and a scenario does not show it: move them apart.

## In one click

A script for CODESYS's own engine (**Tools > Scripting > Execute Script
File**) writes `iron.xml` beside the CODESYS project. **Untested**: written from
the published interface of the scripting API, never run. There is none for the
way in: the published descriptions of `import_xml` disagree on its arguments.

```python
import os
project = projects.primary
path = os.path.join(os.path.dirname(project.path), "iron.xml")
project.active_application.export_xml(path=path, recursive=True, declarations_as_plaintext=True)
```
