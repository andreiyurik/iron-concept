---
status: proposed
type: decision
---

# ADR 0061 — PLC Programs Go to CODESYS and Back as PLCopen XML

## Context

[ADR 0053](0053-plc-logic-in-structured-text.md) keeps a PLC program as
Structured Text in Git. Engineers commission, debug, and download in CODESYS
or TwinCAT, and change code there. Pasting text by hand loses edits.

## Evidence (2026-12-22)

- **Real exports.** Eight files from public repositories, written by CODESYS
  3.5 SP4 to SP18 and TwinCAT 3.5.13, all use the namespace `tc6_0200`,
  although the published 2.01 schema says `tc6_0201`. With the namespace
  replaced, all eight validate against that schema.
- **Where things are.** An application exported whole puts its programs and
  types in vendor `addData` blocks, not in the standard's `types` element.
- **Text.** The scripting API's documentation says an import prefers the
  plain-text declaration if one is present; an export writes it only with the
  option on.

## Decision

- **PLCopen TC6 XML in the dialect the tools write**, namespace included.
- **Our own thin layer**: IronPLC's tokenizer reads the ST and `roxmltree`
  the XML, both already linked. `iron-logic` stays the only crate that names
  IronPLC.
- **Each declaration is carried as structure and as plain text**, so comments
  and layout survive the round trip.
- **An import is an edit of the text in Git, not a replacement**: objects are
  matched by name and only what differs is written, after the project
  validates, through the same equipment gate as any edit.
- **An allow list.** An element IRON does not know is refused; what stays in
  the tool is named.

## What is verified, and what is not

| Claim | How |
|---|---|
| Out and in again gives the same source; the same input gives the same bytes | Tests in CI |
| The exported example has the structure of the 2.01 schema | Checked once by hand with `xmllint`, the schema's namespace replaced. The schema is not in the repository: no licence was found with it |
| The importer reads what the tools write | Run once by hand on the eight files. None is a whole IRON program; each was refused with the reasons named, and later again ([ADR 0062](0062-bringing-in-an-existing-program.md)). The files are not in the repository |
| CODESYS or TwinCAT accepts the export, creates the task, and keeps the text | **Not verified.** Nobody has opened an exported file in either |

## Why the size is bounded

Measured on a development PC, release build, IronPLC 0.262.0, generated
programs: compiling takes about 2 KB of memory for each word or sign (30 000 lines:
330 MB, 1.8 s), and its time grows with the square of the variables declared in
one place (5 000: 2 s; 10 000: 7.5 s; 20 000: stopped after 14 s). The largest of
some 90 public exports has 250 KB of code; the bounds in
[plc-logic.md](../specs/plc-logic.md) are four times that.

## Alternatives

- **`trust-plcopen`** (MIT or Apache-2.0) — brings a second ST parser and is
  published only in Git. Its source was not run.
- **IronPLC's own XML reader** — reads only the 2.01 namespace and ignores what
  it does not know, which would drop code silently.
- **The CODESYS project file** — a closed binary format.
- **Text files through CODESYS's scripting** — needs the tool running for
  every exchange, and carries no task. The guide has a short script for the
  XML instead.

## Trade-offs

- The vendor blocks are known from samples, not from a specification. A new
  one is refused or named, never guessed.
- Programs that use methods, pointers, or libraries cannot be imported, and
  most existing CODESYS projects use some.
  [ADR 0062](0062-bringing-in-an-existing-program.md) says how far that goes.
- An import without the plain-text option loses the comments of each
  declaration changed in the tool.

## Revisit when

- An engineer opens an export in a real CODESYS or TwinCAT.
- IronPLC executes methods or another refused feature.
