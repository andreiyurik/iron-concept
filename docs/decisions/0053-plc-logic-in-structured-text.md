---
status: proposed
type: decision
---

# ADR 0053 — PLC logic in the project, in Structured Text, on IronPLC

## Context

The owner decided on 2026-12-22 that PLC logic belongs to the main project:
written in Structured Text, without a runtime of our own for now, and built
on finished open products where they fit. It is an owner decision, not a
site's request, and nothing has run on a real PLC.

A pump is described today by its tags, alarms, and commands, while the logic
that decides whether it runs sits in another tool. No check sees both. A test
of the pair needs a program that can be stepped cycle by cycle, with its
inputs and its time under the test's control.

## Evidence (2026-12-22)

Licences are read from each repository's licence files.

| Candidate | Licence | Checks and executes | Stepping with our inputs and time | How IRON could use it |
|---|---|---|---|---|
| [IronPLC](https://github.com/ironplc/ironplc) 0.262.0 | MIT | ST, Ed. 2 and part of Ed. 3; own bytecode and VM | Yes, in its Rust crates. Its CLI and MCP `run` tool take no inputs | Rust crates, from Git |
| [truST](https://github.com/johannesPettersson80/trust-platform) 0.47.1 | MIT or Apache-2.0 | ST through generated Rust, ST unit tests, PLCopen import and export | Documented, through its running runtime | Program with a 270 MB compiler download; its `trust-plcopen` crate alone |
| [RuSTy](https://github.com/PLC-lang/rusty) 1.0.9 | LGPL-3.0 | ST to native code through LLVM 21 | Needs a harness; the standard timers read the real clock outside a test feature | Separate program only |
| [STruC++](https://github.com/Autonomy-Logic/STruCpp) 1.0.1-rc4 | GPL-3.0, runtime exception | ST to C++, tests written in ST | `ADVANCE_TIME` in its own test language | Separate program, needs a C++ compiler |
| [matiec](https://github.com/beremiz/matiec) | GPL-3.0 | ST and IL to C | By a C harness | Separate program |
| [nautilus](https://github.com/joyautomation/nautilus) 0.24.0 | Apache-2.0 | ST, LD, FBD, SFC in Go | YAML tests in virtual time | Separate program, itself a SCADA |
| [TcUnit](https://github.com/tcunit/TcUnit) | MIT | Unit tests inside TwinCAT | Runs in TwinCAT | Beside IRON, on the engineer's side |

Only IronPLC was run. A two-pump program (start and stop, 3 s contactor
feedback timeout, 2 s overcurrent latch, duty and standby) compiled in about
6 ms, and 400 cycles in closed loop with a simulated motor took under 2 ms, a
single run on a loaded laptop. Every timer fired in the expected cycle, two
runs printed identical output, and two planted mistakes were reported at
their exact positions. The other rows come from sources and documentation. No
project named "virtual-plc" that fits was found.

[CODESYS](https://content.helpme-codesys.com/en/CODESYS%20Development%20System/_cds_cmd_import_plcopenxml.html)
and [TwinCAT](https://infosys.beckhoff.com/content/1033/tc3_userinterface/2531232139.html)
document a PLCopen XML import. No import was tried.

## Decision

- **IronPLC compiles and executes the program**, linked as Rust crates
  behind `crates/iron-logic`, the only crate that names it. IRON takes the
  release tag, and `Cargo.lock` pins its commit.
- **The program's `VAR_INPUT` and `VAR_OUTPUT` are the interface**, matched
  to tags and commands by name. The address stays in `config/`; the direction
  is standard ST rather than a new key in YAML.
- **`plc/` is outside `config/`** and invisible to the runtime crates: the
  site does not execute it, so it must not change the config hash or stop a
  server from starting.
- **The process simulator plays the field.** The same `simulate:` generators
  as in `iron dev`, stepped once per PLC cycle.
- **No download to a PLC.** Export is a file for the engineer's tool;
  `trust-plcopen` is the first candidate to build it on.

The behavior is specified in [plc-logic.md](../specs/plc-logic.md).

## Alternatives

- **IronPLC as a separate program** — neither its CLI nor its MCP server can
  change an input between cycles, so a closed loop is impossible.
- **Tests written in ST** — a second test language that sees neither alarms
  nor tags.
- **A binding file or a `plc:` key on each tag** — one more place to keep in
  step; a naming rule needs none. Revisit for existing programs, below.
- **Our own ST interpreter** — the work the owner asked not to repeat.

## Trade-offs

- IronPLC is not on crates.io, so `deny.toml` allows its repository as the one
  Git source, and it depends on `paste`, which is unmaintained
  (RUSTSEC-2024-0436): an exception with an expiry.
- It is pre-1.0 and mostly one author's work, and its crates promise no
  stability. The wrapper is one file; a replacement has to supply the same
  handful of functions.
- The `iron` binary carries a compiler that a running site never calls. The
  unstripped release binary grows from 22.4 to 43.2 MB (measured in review,
  x86_64, rustc 1.98.1), the amd64 `.deb` in CI from 8.1 to 10.9 MB.
- Its parser and passes recurse without a limit, nested subscripts take
  exponential time, and an array is expanded element by element, so hostile
  or generated code could end the process, the MCP server included. IRON
  bounds nesting and size before compiling and compiles on its own thread
  with a 256 MB stack.
- Its numbers are not proven equal to CODESYS or TwinCAT. A scenario tests
  logic, not the target's compiler.
- A program written elsewhere must rename its interface or add a wrapping
  `PROGRAM`.

## Revisit when

- An engineer brings an existing program whose names cannot follow the rule.
- IronPLC stops being maintained, or a program behaves differently on a real
  controller than in a scenario.
- A site needs ladder or function block diagrams, which IronPLC does not
  read.
