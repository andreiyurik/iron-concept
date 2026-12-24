---
status: draft
type: spec
depends-on: [architecture, testing, command-path, protocol-drivers]
---

# PLC logic in the project

A PLC program in Structured Text (IEC 61131-3) lives beside the tags,
alarms, and commands it serves. `iron validate` compiles it and checks both
sides agree; `iron test --sim` executes it against the process simulator.
Then the same text goes into the engineer's own tool. Why, and on what
evidence: [ADR 0053](../decisions/0053-plc-logic-in-structured-text.md).

**Status:** checked and executed off the hardware. **Nothing here has run on
a real PLC**, and IRON has no PLC runtime
([plc-runtime.md](plc-runtime.md) stays exploration). A passing scenario
says the logic does what the scenario asks; it says nothing about the target's
timing, I/O wiring, or compiler. Protection stays in the PLC and in
hard-wired circuits, and is proven on site.

## Where it lives

```
plc/
  ps_plc/          the program of the PLC behind the connection ps_plc
    pump.st        FUNCTION_BLOCK FB_Pump
    station.st     PROGRAM Station: its VAR_INPUT and VAR_OUTPUT are the interface
    task.st        CONFIGURATION: the cycle time
    names.yaml     the program's own names for tags and commands (optional)
```

- Every `.st` file in `plc/<connection>/` and below it forms one program,
  and the directory MUST be named after an entry of
  `config/connections.yaml`. A `.st` file directly in `plc/`, the project's
  or a [package's](packages.md#in-the-project), is shared: it is compiled
  with every program, and without any program it is an error. A project
  without `plc/` is unchanged in every respect. `REQ-PLC-001 unit`
- Only `iron validate`, `iron test`, and `iron explain` read `plc/`. The
  server and the edge MUST NOT load it, and it MUST NOT change the
  [config hash](config-lifecycle.md#config-hash): IRON never executes this
  logic on a site. `REQ-PLC-002 unit`
- IRON MUST NOT offer an operation that writes a program into a PLC, starts
  it, or stops it. The engineer's tool does that. `REQ-PLC-014 review`

## The program

- The language is IEC 61131-3 Edition 2 Structured Text, the subset the
  common tools share, plus notations they write: `//` comments, an empty `VAR`
  block, a missing semicolon after `END_IF` and the like, `STRING(80)` for
  `STRING[80]`, enumerations with numbers and a base type, `Type.value`, bit
  access (`word.3`), `CONTINUE`, `LTIME`, `TIME()`, a call argument left empty
  (`PT := ,` keeps the input's last value), and the pragmas `attribute`,
  `region`, `text`, `info`, and `warning`, which IRON ignores. Any other
  pragma, such as `{IF ...}`, MUST be refused: it can change what is compiled.
  A problem the compiler reports MUST appear in `iron validate` at its file, line, and column, with the compiler's
  own code, and never name an option of the compiler that `iron` lacks.
  An attribute not documented as leaving the logic alone (`hide`, `symbol`,
  and the like do) MUST be named: IRON does not simulate what it does.
  `REQ-PLC-003 unit`
- A directory MUST declare exactly one program instance, in a task whose
  `INTERVAL` is a whole number of milliseconds. IRON assumes no cycle time:
  every timer in the program depends on it. `REQ-PLC-004 unit`
- `iron validate` MUST refuse, at its line and before compiling, code the
  compiler cannot survive: more than 256 levels of blocks, parentheses, and
  operators of one expression together, a variable reached through more than 8
  members and subscripts, an `IF` with more than 1000 `ELSIF` branches,
  counting those of the blocks around it, and a
  declaration that holds more than 65 536 array elements and variables,
  types it uses included. A compiler that stops without a diagnostic MUST be
  an error, never the end of the process that asked. `REQ-PLC-016 unit`
- The source of one PLC MUST be refused, at the place that exceeds it, above
  1 MB, 250 000 words and signs, 16 comments that are never closed, or 5 000
  variables declared in one block, structure, or configuration: the compiler's
  memory grows with the source and its time with the square of the variables
  and of the open comments. `REQ-PLC-023 unit`
- `iron validate` MUST end with an answer for any source. A syntax error, and
  every subscript, makes the compiler read what is nested around it twice at
  each level, so code of which it could read more than 10 000 words again is
  refused at its line: about 11 parentheses inside one another. So are types
  that together hold more than 250 000 variables, counting those of the types
  inside them each time, because the compiler copies them. A compiler that has
  not finished after 60 s is an error; until it ends, no other check starts and
  each is refused at once. A process whose memory limit leaves less than the
  source needs is an error too ([ADR 0064](../decisions/0064-the-compiler-runs-inside-limits.md)).
  `REQ-PLC-027 unit`
- A program that IronPLC translates wrongly because of its size MUST be
  refused, never simulated: an `IF`, `CASE`, or loop that compiles to more than
  32 KB, a program or block with a jump and more than 64 KB, and more than
  65 536 different constants. The compiler cuts the longer distance or number
  to 16 bits, and a scenario would execute other code than the text says.
  `REQ-PLC-028 unit`
- A variable of the program or of a list may keep its address
  (`AT %MW4 : INT`); a scenario treats it as any variable. What a scenario
  would compute wrongly MUST be refused: an address used without a name, one
  inside a function block, and two variables that may share memory. The text
  does not say whether the PLC counts `%MW1` in words (bytes 2 and 3) or in
  bytes (bytes 1 and 2), so both are checked, unless neighbours such as `%MW0`
  and `%MW1`, both `INT`, are apart only in words. Then IRON assumes words for
  the whole program and MUST say so once: on a PLC that counts bytes those
  variables overwrite each other, and a scenario does not show it.
  `VAR_IN_OUT` of a program or function block MUST be refused too: IronPLC
  does not execute it. A function may have one. `REQ-PLC-017 unit`
- A file may hold one list of global variables: `VAR_GLOBAL` blocks outside a
  `CONFIGURATION`, named after the file, so `GVL.st` is the list `GVL` and
  `GVL.count` its variable. A name that would mean two variables, in two lists
  or in a list and the block that uses it, MUST be refused, and so MUST two
  lists with one name, a shared or a package's list included. `REQ-PLC-025 unit`
- A list or an enumeration with the attribute `qualified_only` is reached only
  through its name, in CODESYS and in TwinCAT. A bare use of its variable or
  value MUST be an error at its line, and the hint gives the name to write
  (`GVL.count`, `E_Mode.off`). A local variable of the same name, a parameter,
  a member, a function, and a letter of a literal (`T#2s`) are no such use.
  `REQ-PLC-029 unit`
- The hint for `GVL.count` where nothing is called `GVL` MUST name both causes:
  it is not declared, or it is a list, which is named after its file. It names
  the list that holds `count`, if one does, and leaves the answer to the
  compiler when that suggests a name. The hint
  for a call of an array's element (`pumps[i]();`), which IRON does not
  execute, MUST say to give each instance its own name. `REQ-PLC-030 unit`
- A UTF-8 byte order mark and CRLF line ends are accepted. A file that is not
  UTF-8 (an older Windows tool writes the system's code page) MUST be an
  error at its first such byte, beside the rest of the project's diagnostics.
  A file whose name starts with a dot, such as an editor's lock
  `.#pump.st`, is not a source. `REQ-PLC-018 unit`

## Binding: the address is written once

The tag's `source` or the command's `target` owns the address IRON uses. The
program declares a variable with the same name, a dot
written as an underscore:

| IRON | Program | Direction |
|---|---|---|
| command `station.run` | `VAR_INPUT station_run : BOOL;` | the Command Service asks |
| tag `pump_1.motor_current` | `VAR_INPUT pump_1_motor_current : REAL;` | the field drives it, the PLC reads it and publishes it |
| tag `pump_1.fault` | `VAR_OUTPUT pump_1_fault : BOOL;` | the program computes it |
| tag `station.run`, beside the command | the command's `VAR_INPUT` | shows what the command wrote |

- Every tag and command on the connection MUST have its variable in the
  program's `VAR_INPUT` or `VAR_OUTPUT`, with the matching type, and a
  command's variable MUST be a `VAR_INPUT`. Names compare without case, and
  two paths that give one name are an error. `REQ-PLC-005 unit`
- An existing program keeps its own names. The optional file
  `plc/<connection>/names.yaml` MUST give a tag or command the program's
  variable in place of the default name, whatever section or list declares it,
  a shared or a package's list included.
  Outside `VAR_INPUT` and `VAR_OUTPUT` the code says the direction: the program
  computes what it assigns. An unknown tag or variable, a structure or array,
  and a driven variable the compiler holds constant are errors at the line in
  that file, which is reviewed like the program. Any other YAML file under
  `plc/` MUST be an error: its names would be lost. `REQ-PLC-024 unit`

  ```yaml
  pump_1.fault: xP1_Flt
  station.run: xRemoteStart
  ```

- A `VAR_INPUT` that no tag or command names MUST be reported as a warning:
  nothing drives it in a scenario. So MUST one that a tag or command names
  and the program never reads. `REQ-PLC-006 unit`
- The section says who drives a tag, and the program's body MUST confirm it:
  a tag's `VAR_OUTPUT` that the program never assigns, and a tag's
  `VAR_INPUT` that it does assign, are errors. Otherwise a scenario would
  test a value that nobody computes, or one its generator overwrites. A
  command's variable may be assigned: a program clears the request it has
  served. `REQ-PLC-015 unit`

| Tag type | Structured Text |
|---|---|
| `bool` | `BOOL` |
| `int16`, `uint16` | `INT`; `UINT` or `WORD` |
| `int32`, `uint32` | `DINT`; `UDINT` or `DWORD` |
| `float32`, `float64` | `REAL`, `LREAL` |

A tag's `simulate:` does not say which way it points: a computed tag has one
too, for `iron dev`, and for the generators that read it. What stays
undetected is a field signal that the program also assigns in `VAR_OUTPUT`.

A tag with `scaling` exchanges its raw value with the program. A tag and a
command with the same path are one variable: the command writes it and the
tag reads it back. Assigning the variables to the PLC's own registers is
still done by hand in the engineer's tool, from the list `iron plc export` prints.

## Executing it in a scenario

`iron test --sim` ([testing.md](testing.md#level-3--simulation-scenarios))
runs the program one cycle at a time in simulated time:

- Each cycle MUST take the field's values, run the program once at that
  instant, and publish what it computed, then evaluate derived tags and
  alarms. The field's values come from the tags' `simulate:` generators,
  stepped once per cycle and reading the previous cycle's outputs. The same
  project and scenario MUST give the same result. `REQ-PLC-007 unit`
- `set` drives a tag the program reads, and holds it from then on in place of
  its generator. `command` writes a command's value after checking its type
  and `limits`. Setting a tag the program computes or a command writes MUST fail the scenario, as
  MUST a command no program receives. `REQ-PLC-008 unit`
- `expect` MUST accept a tag path with a value beside an alarm with a state,
  and a failure MUST name both the expected and the actual value. Numbers
  are equal within 1e-6. `REQ-PLC-009 unit`
- A program that stops with a fault, or does not finish a cycle within its
  budget, MUST fail the scenario with the reason instead of hanging it.
  `REQ-PLC-010 unit`

```yaml
timeline:
  - { t: 0s, set: { pump_1.contactor_closed: false } }   # the starter never closes
  - { t: 1s, command: { station.run: true } }
assertions:
  - { at: 4500ms, expect: { pump_1.fault.trip: active, pump_2.running: true } }
```

A scenario's `command` stands for a write the Command Service has already
accepted: roles, confirmation, cooldown, and `max_step` are not exercised
here. Polling and transport delays are not simulated either: a tag changes in
the cycle that computes it. Without `plc/`, generators do not feed scenarios.
`iron dev` does not execute the program; its tags move by `simulate:`.

## Into the engineer's tool and back

The engineer keeps working in CODESYS or TwinCAT; the text in Git stays the
source. PLCopen TC6 XML carries the program both ways. Step by step:
[guides/codesys.md](../guides/codesys.md). Why, and what is verified:
[ADR 0061](../decisions/0061-the-codesys-exchange.md). **No CODESYS or TwinCAT has
opened an exported file yet.**

- `iron plc export` MUST write the program's types, functions, function
  blocks, programs, global variables, and task as PLCopen TC6 XML, the same
  bytes for the same input, and list every bound variable with the address
  from `config/` and its own `AT` address. Mapping the variables to registers stays a manual step.
  `REQ-PLC-013 integration`
- For a value in Modbus registers that list MUST give their number and, when it
  matters, the order of words and bytes: the one IRON uses, from the address or
  its connection. `REQ-PLC-031 unit`
- Importing an unchanged export MUST change nothing, and an edit made in the
  tool MUST change only the declaration or body that differs, in the file that
  holds it, with that file's line ends. A new object gets its own file; one
  missing from the export stays and is named, and so is one that lost all its
  code. Shared files are part of the exchange, but an import that would
  change a [package's](packages.md) file MUST be refused. `REQ-PLC-019 unit`
- Nothing may be dropped silently. What changes the meaning of the program and
  cannot be carried MUST be refused at its line, with nothing written: bodies in
  LD, FBD, SFC, or IL, actions, methods, properties, pointers, tasks without a
  fixed interval, and any element IRON does not know. So MUST a declaration whose structure and plain text
  disagree. What stays in the tool MUST be named once: libraries, pragmas
  the plain text does not have, a watchdog, metadata, and comments the export
  lost or holds only in its structure. `REQ-PLC-020 unit`
- An object that IRON cannot carry or compile MUST be left out, and named with
  the reason, only when no task's program and nothing in Git uses it, directly or
  through other objects; what uses it is left out and named too. Otherwise the
  import MUST be refused, as MUST one that would bring nothing.
  `REQ-PLC-026 unit`
  How far that goes today: none of eight public exports imports untouched
  ([ADR 0062](../decisions/0062-bringing-in-an-existing-program.md)).
- An imported file is hostile input: a document type or entity, more than 64
  nested elements, a tag over 8 KB or with more than 64 attributes, more than 16
  namespace prefixes, or a file over 16 MB MUST be refused before the document
  is built. `REQ-PLC-021 unit`
- An import MUST write nothing unless the whole project then validates, and
  like any change of a program it is left to a person over MCP (REQ-AGT-019).
  An export MUST NOT overwrite a file that IRON did not write, which may hold
  the engineer's changes. `REQ-PLC-022 integration`

The export carries each declaration twice, as the standard's structure and as
the vendor's plain text, which keeps comments and layout. An import prefers the
plain text. Without it, a declaration that means the same keeps the text in
Git, and a changed one loses its comments, which is reported.

Two differences from the PLC are named, not refused: a scenario does not call
`CheckBounds` and the like by itself, so an index outside its array stops the
program; and tasks that only serve the tool's visualization are left out.

## What an agent sees

- `iron explain` on a bound tag or command MUST name the program, the
  variable, its type, and its direction. `REQ-PLC-011 unit`
- `iron validate` (also over MCP) answers with the diagnostics above. The only
  MCP tool that can write a `.st` file is `plc`, and only a person accepts it.
- A change under `plc/` can move equipment, so the review operation MUST list
  every one and require a person's approval, as it does for commands and
  rules. `REQ-PLC-012 unit`

## With device types

A [device type](device-types.md) expands to ordinary tags and commands before
the binding above, so an instance's tags bind like any others and an error
points at the type's line. `examples/pump_logic` describes its pump once this
way.

Not built: a type that names the function block implementing it, with the
block's call for each instance generated into the `PROGRAM`. Until then the
program writes one call per pump by hand.
