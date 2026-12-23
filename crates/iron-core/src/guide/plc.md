# PLC logic (`plc/<connection>/*.st`, optional)

The program of the PLC behind a connection, in Structured Text (IEC 61131-3
Edition 2 and the common notation of CODESYS). `iron validate` compiles it and checks it
against the tags and commands on that connection:

- `VAR_INPUT` and `VAR_OUTPUT` of the one `PROGRAM` are the interface. The tag
  `pump_1.fault` is the variable `pump_1_fault`, with the matching type
  (`bool` BOOL, `int16` INT, `uint16` UINT, `int32` DINT, `uint32` UDINT,
  `float32` REAL, `float64` LREAL). Addresses stay in `config/`, never in ST.
- A command is a `VAR_INPUT`. A tag the field drives is a `VAR_INPUT`, a tag
  the program computes is a `VAR_OUTPUT`.
- An existing program keeps its names: `plc/<connection>/names.yaml` maps a tag
  or command to its variable, one line each: `pump_1.fault: xP1_Flt`. Any
  variable of the program or a global one will do. It is reviewed like the program.
- The program assigns every bound `VAR_OUTPUT` and never a field `VAR_INPUT`. No
  `VAR_IN_OUT` of a block, no address without a name.
- A `.st` file directly in `plc/`, or in a package's, is shared by every program.
- `VAR_GLOBAL` in `GVL.st` is the list `GVL`. Under `{attribute 'qualified_only'}`
  only `GVL.count` is valid, never `count`; the same goes for an enumeration's values.
- Call a function block by its instance's name, never through an array index.
- A `CONFIGURATION` gives the cycle time: `TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);`.

Prove every change with a scenario: `set` drives what the program reads,
`command: { station.run: true }` sends a command, and
`expect: { pump_1.running: true }` checks a tag. The other field inputs follow
their `simulate:` generators. A passing scenario proves the logic, not the
real PLC, and IRON never downloads a program: `iron plc export` writes it as
PLCopen XML for CODESYS or TwinCAT, and `iron plc import FILE` brings the
engineer's changes back. A person must approve every
change under `plc/`: it can move equipment.
