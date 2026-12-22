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
3. Map each variable to its register in the device's I/O mapping. The export
   prints the list; the addresses must be the ones IRON reads.
4. Build, download, and test on site as usual. IRON never does this for you.

## Back

1. Once: **Tools > Options > PLCopenXML > Additionally export declarations as
   plain text**. Without it the comments in a changed declaration are lost.
2. Select **Application**, then **Project > Export PLCopenXML**, and save the
   file in the IRON project.
3. Read the diff, then take it:

```bash
iron plc import from_codesys.xml --dry-run
iron plc import from_codesys.xml
iron test --sim
iron review
```

An import refuses what IRON cannot check or execute, such as ladder, methods,
or pointers, and names what stays in the tool, such as libraries. Everything is
listed in [plc-logic.md](../specs/plc-logic.md#into-the-engineers-tool-and-back).

## In one click

Two scripts for CODESYS's own engine (**Tools > Scripting > Execute Script
File**). **Untested**: written from the published interface of the scripting
API, never run. The file is `iron.xml` beside the CODESYS project.

```python
import os
project = projects.primary
path = os.path.join(os.path.dirname(project.path), "iron.xml")
project.active_application.export_xml(path=path, recursive=True, declarations_as_plaintext=True)
```

```python
import os
project = projects.primary
path = os.path.join(os.path.dirname(project.path), "iron.xml")
project.active_application.import_xml(path, ConflictResolve.Replace)
```

The second replaces objects of the same name in the open project. Save first.
