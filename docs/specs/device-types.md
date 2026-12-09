---
status: draft
type: spec
depends-on: [tag-model, alarm-engine, command-path, expressions]
---

# Device Types

Nobody hand-writes 100,000 tags. Real plants are built from repeating
equipment: the same pump 40 times, the same air handler 12 times. Device types
are IRON's answer — define the shape once, instantiate it per device, override
only what differs. (Ignition users know this as UDTs; Rails users as models.)

## Defining a type

```yaml
# config/types/centrifugal_pump.yaml
type: centrifugal_pump
params:                          # filled in at instantiation
  plc: {}                        # connection alias
  base: {}                       # register base address
  rated_current: { default: 12.0 }

tags:
  running:
    source: "modbus://{plc}/coil/{base}"
    type: bool
  current:
    source: "modbus://{plc}/holding/{base + 0x10}"
    type: float32
    unit: "A"
    range: [0, "{rated_current * 1.5}"]
    deadband: 0.2
    alarms:
      high:
        limit: "{rated_current * 1.1}"
        priority: 2
        message: "Pump overcurrent"

commands:                        # generated into config/commands/, never config/tags/
  start:
    target: "modbus://{plc}/coil/{base + 0x20}"
    type: bool
    requires_role: operator
    requires_confirm: true
    feedback_tag: "{instance}.running"
    feedback_timeout: 5s

dashboard:                       # default widget composition for one instance
  - { type: status, tag: "{instance}.running" }
  - { type: numeric, tag: "{instance}.current" }
```

## Instantiating

```yaml
# config/tags/line_1.yaml
instances:
  pump_01: { type: centrifugal_pump, plc: plc_01, base: 0x0100 }
  pump_02: { type: centrifugal_pump, plc: plc_01, base: 0x0200 }
  pump_03:
    type: centrifugal_pump
    plc: plc_02
    base: 0x0100
    rated_current: 18.0          # override per instance
    tags:
      current:
        alarms:
          high: { limit: 21.0 }  # deep override when convention isn't enough
```

Three lines per pump instead of forty. `iron validate` expands instances and
validates the result exactly as if the tags were written by hand — the
expansion is deterministic and inspectable (`iron explain --effective pump_03` prints the
resulting YAML).

## Normative rules

- A type MUST keep tags and commands in separate sections; expansion writes
  them to separate config trees, preserving READ/WRITE separation. `REQ-TYP-001 unit pending`
- Parameter substitution is explicit (`{…}`) and evaluated once, at
  expansion, in the expansion context of the one expression language
  ([expressions.md](expressions.md)) — the same grammar as derived tags,
  with type parameters as the only names. Nothing Turing-complete, no second
  templating syntax.
- A type MAY contain derived tags. Substitution happens first, so
  `derived: "{instance}.current / {rated_current} * 100"` expands to an
  ordinary runtime expression over the instance's tags. Logic beyond that is
  a plugin ([extensions.md](extensions.md)).
- Types MAY extend other types (`extends: pump`), single inheritance only.
- Changing a type re-expands all instances; `iron validate` reports the full
  diff of effective configuration, so a one-line type edit that touches 40
  pumps is reviewed as exactly that.

## Importing the real world: IO lists

Plants do not start from YAML — they start from an instrument/IO list, usually
an Excel sheet from the electrical designer. IRON treats that as a first-class
input:

```bash
iron generate from-io-list ./P-2024-117_IO_List.xlsx \
  --map "Tag No=name, Description=description, Range Min=range.0, \
         Range Max=range.1, Signal=signal, Address=source"

# → generates config/tags/*.yaml (and a report of rows it could not map)
# ✅ 412 tags generated
# ⚠️  17 rows skipped: no address column value (listed in import-report.md)
```

### What a row becomes

Each row becomes one tag. The `--map` targets, and the column headers the
interactive mapping recognizes without asking twice, are:

| Target | Becomes | Recognized headers (case and spacing ignored) |
|---|---|---|
| `name` | the tag's key | Tag, Tag No, Tag Name, Tag Number, Name |
| `area` | the first segment of the tag name | Area |
| `connection` | the host of the source URI | PLC, Controller, Connection |
| `source` | the address | Address, Modbus Address, Register |
| `type` | `type` | Type, Data Type |
| `description`, `unit`, `signal`, `scan_rate`, `deadband` | the field of that name | Description, Service · Unit, Units, Eng Unit · Signal, Signal Type |
| `range.0`, `range.1` | `range` | Range Min, Min, LRV · Range Max, Max, URV |

- The key is the name lowercased, with every run of characters other than
  ASCII letters and digits replaced by `_` (`TT-101` → `tt_101`), and `t_`
  in front of a leading digit (`101-PT` → `t_101_pt`), so it is usable in an
  expression. The area is made a key the same way.
- The area comes from the mapped column, else from `--area`. The connection
  comes from the mapped column, else from `--connection`.
- An address that is already a source URI is used as written. An address in
  Modicon datasheet notation becomes a Modbus source on the row's
  connection: `0xxxx` → `coil`, `1xxxx` → `discrete`, `3xxxx` → `input`,
  `4xxxx` → `holding`, with five or six digits or the `4x0001` form
  (`0x…` is hexadecimal, never coil notation, and is not converted), and
  the address one less than the number after the table digit
  (`40001` → `holding/0`). The importer MUST perform this conversion
  ([protocol-drivers.md](protocol-drivers.md)) and MUST list every
  conversion in the report. `REQ-TYP-002 unit`
- Without a `type` column, a coil or discrete input is `bool` and a
  register is `float32`; every such assumption is listed in the report,
  since a wrong type is a plausible-looking wrong number.
- New tags of an area go into the file that already holds the area, else
  into `config/tags/<area>.yaml`.
- Every imported tag MUST carry `evidence`
  ([config-lifecycle.md](config-lifecycle.md#evidence-where-a-fact-comes-from)):
  `document` the file's path relative to the project root, or only its
  name when it lies outside the project, so no local path is committed;
  `at` `sheet '<sheet>', row <row>` with the sheet's row number. The import
  report names the file the same way. `REQ-TYP-006 unit`

### Rules

- The importer MUST write only through the edit operations
  ([config-lifecycle.md](config-lifecycle.md)), and MUST NOT change or
  replace a tag that already exists: a row naming one is skipped. Running
  the import twice adds nothing the second time. `REQ-TYP-003 integration`
- A row whose tag would not validate MUST be skipped with the validator's
  diagnostic; the valid rows are still imported. A project that was
  invalid before the import is not imported into. `REQ-TYP-004 integration`
- Every row that was not imported MUST appear in the report
  (`import-report.md` in the project root) with its sheet row number and
  the reason. `REQ-TYP-005 integration`
- Without a terminal and without `--map`, the command refuses and prints
  the mapping it would have proposed as a ready `--map` argument: a script
  never runs on a guess.

Combined with device types (`--type-by "Equipment Type"` maps rows to
instances), an integrator turns the project IO list into validated
configuration in minutes — the single largest time sink in traditional SCADA
engineering.

## Standard library

IRON ships starter types: `centrifugal_pump`, `valve_onoff`, `control_valve`,
`motor`, `tank`, `ahu`, `greenhouse_zone`. They are conventions to copy and
adapt, not certified equipment models.
