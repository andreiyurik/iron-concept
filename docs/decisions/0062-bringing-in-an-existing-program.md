---
status: proposed
type: decision
---

# ADR 0062 — An Existing PLC Program Keeps Its Own Names

## Context

The exchange of [ADR 0061](0061-the-codesys-exchange.md) served programs
written for IRON. A program that already runs in a plant has its own variable
names, `%MW` addresses, variable lists, and blocks IRON cannot execute. All
eight public exports tried first were refused.

## Decision

- **A flat file of names**, `plc/<connection>/names.yaml`, from tag or command
  to variable. The program is not touched, and `config/` stays free of PLC
  names, so a site's configuration hash does not depend on them.
- **The code says the direction** of a variable outside `VAR_INPUT` and
  `VAR_OUTPUT`: what the program assigns, it computes.
- **The notation of CODESYS and TwinCAT where IronPLC's meaning is
  documented**, each switched on by name and tested. IronPLC defines an empty
  argument (`PT := ,`) as one left out, so the input keeps its value.
- **Addresses stay in the text.** IronPLC gives each variable its own memory,
  so variables that may overlap are refused. Where neighbours such as `%MW0` and
  `%MW1` are apart only when counted in words, IRON assumes words for the whole
  program and warns once: refusing would reject the most common layout.
- **One file is one variable list**, named after the file, as the tools do.
- **Part of a project may come in, by reachability.** What no task's program and
  nothing in Git uses is left out by name. Anything reached refuses the import:
  half a program computes something else.

## Evidence (2026-12-22)

Run once by hand on the eight exports of ADR 0061, with a `task.st` added where
the file has a program and no task. **None of the eight imports untouched.** One, a complete driver
test for a Schneider M251 with 40 `%MW` variables, imports whole after one
expression is changed in the tool: it reads a character of a string by index. A scenario then drives it under its own
names, and its sine wave has the amplitude and period its comments give.
What still blocks the files, one file under several reasons:

| Reason | Files of 8 |
|---|---|
| Uses a vendor library, or a type missing from the export | 4 |
| Methods | 3 |
| Pointers | 4 |
| Holds no program | 3 |
| Tasks without a fixed interval; several programs; actions and graphical bodies | 1 |
| A character of a string by index | 1 |

Of 84 exports found by a code search on GitHub, most of them libraries and
samples, 33 hold no program and 5 import untouched: one oven control, one timer
sample, and three whose program is empty.

The files are not in the repository; the test fixture is our own program with
the same constructs.

## Alternatives

- **Names in the tag** (`plc: xP1_Flt`) — puts the program's internals into the
  site's configuration and its hash.
- **A wrapper `PROGRAM`** — a second program to keep in step with the first.
- **Names by comment or pragma in the code** — the engineer's tool may drop them.
- **IronPLC's whole CODESYS dialect** — also accepts methods and pointers, whose
  execution here nobody has checked.
- **Import what is readable and stub the rest** — a scenario would pass or fail
  on code that is not in the PLC.

## Trade-offs

- Most existing projects are still refused: they use libraries, methods, or
  actions, or run several programs.
- An unreachable block that is left out must be kept in the PLC tool.
- The overlap check refuses some layouts that are fine on one device, because
  the text does not say how it counts addresses. It also accepts one that is
  wrong on another: with neighbours at `%MW0` and `%MW1` on a PLC that counts
  bytes, a scenario passes on variables that overwrite each other there.

## Revisit when

- IronPLC executes methods, `VAR_IN_OUT` of a block, or characters of a string.
- An engineer's own project is refused for a reason not named here.
