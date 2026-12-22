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

One file is one type, named by the file. This is
`config/types/centrifugal_pump.yaml`, shortened:

```yaml
description: Centrifugal pump on a direct-on-line motor
params:                                   # what an instance fills in
  plc: { type: text }                     # no default: required
  base: { type: integer, description: "First address of the pump's block" }
  rated_current: { default: 12.0 }        # optional; the default gives its type

tags:                                     # the fields of config/tags/
  running:
    source: modbus://{plc}/discrete/{base}
    type: bool
  current:
    source: modbus://{plc}/input/{base + 0x10}
    type: float32
    unit: "A"
    range: [0, "{rated_current * 8}"]     # a value that starts with {…} is quoted
    alarms:
      high:
        limit: "{rated_current * 1.1}"
        priority: 2
        message: "{instance}: motor current above rated"

commands:                                 # the fields of config/commands/, rules included
  run:
    target: modbus://{plc}/coil/{base}
    type: bool
    requires_confirm: true
    feedback_tag: "{instance}.running"
```

## Instantiating

In any file under `config/tags/`:

```yaml
instances:
  pump_01: { type: centrifugal_pump, plc: plc_01, base: 0x0100 }
  pump_02: { type: centrifugal_pump, plc: plc_01, base: 0x0200 }
  pump_03:
    type: centrifugal_pump
    plc: plc_02
    base: 0x0100
    rated_current: 18.0
    tags:
      current:
        alarms:
          high: { limit: 21.0 }           # this pump alone
    commands:
      run: null                           # this pump has no remote start
```

The instance's name is the area of its tags and commands:
`pump_03.current`, `pump_01.run`. One line per pump; `iron explain
--effective pump_03` prints the YAML it stands for, `iron explain
centrifugal_pump` the parameters and the instances.

## Normative rules

- A type MUST keep tags and commands in separate sections; its `tags`
  expand only into tags and its `commands` only into commands, so the
  READ/WRITE separation holds inside a type as outside it. `REQ-TYP-001 unit`
- A type file is `config/types/<name>.yaml`, the name one path segment, and
  holds only `extends`, `description`, `params`, `tags`, `commands`, and
  `dashboard`, under the schemas of tags, commands, and dashboards. Anything else MUST be an error.
  A type that no instance uses and no type extends MUST be reported as a
  warning (IRON-W100): its content was not checked. `REQ-TYP-007 unit`
- **Inheritance.** A type MAY extend one other (`extends: motor`). Its
  sections merge onto the parent's by the rule for overrides below, and it
  may add parameters, tags, and commands. An unknown parent and a cycle
  MUST be errors (IRON-E102). `REQ-TYP-008 unit`
- **Parameters.** A parameter has an optional `type` (`number`, `integer`,
  `bool`, `text`), `default`, and `description`; without a default it is
  required. A default without a `type` gives the parameter the type
  `number`, `bool`, or `text`. `null` is no value and no
  default. A default a child type inherits is checked against the type the
  child gives. A missing parameter (IRON-E105), one the type lacks
  (IRON-E104), and a value of another type (IRON-E106) MUST be errors at
  the instance. `REQ-TYP-009 unit`
- **Substitution.** `{…}` in any value of a type or an override is replaced
  once, at expansion, by the expansion context of the one expression
  language ([expressions.md](expressions.md#expansion-context)); the names
  are the type's parameters and `instance`. There is no other templating,
  names are never substituted, and a parameter's own value holds no `{…}`.
  A `{…}` that does not parse, names something else, or was left without
  the quotes YAML needs MUST be an error (IRON-E108). `REQ-TYP-010 unit`
- **Size.** One value expanded from `{…}` that is longer than 10,000 bytes, and
  instances that together expand to more than 64 MiB of text or 2,000,000
  values, MUST be errors (IRON-E108) at the value and at the instance that
  crosses the limit, found before the memory is taken. `REQ-TYP-027 unit`
- **Overrides.** `tags` and `commands` of an instance merge onto the
  type's: a mapping merges key by key, any other value replaces, and `null`
  removes. An override naming a tag or command the type lacks, and a `null`
  with nothing to remove, MUST be errors (IRON-E107): a misspelt override
  never passes silently. `REQ-TYP-011 unit`
- An instance name MUST be one path segment and its `type` one that exists
  (IRON-E103). `REQ-TYP-012 unit`
- Tags and commands written by hand MAY share the area of an instance; that
  is how one device gets a tag its type does not have. The same path from
  both, and two instances of one name, MUST be errors (IRON-E109). `REQ-TYP-013 unit`
- **Where an error points.** The expanded result passes the same validator
  as hand-written files. A diagnostic on it MUST name the instance and point
  at a line a person can change: at the override that wrote the value; at
  the type, once, when every instance expanded from that line has the error;
  otherwise at the parameter the instance passes. Where a rule's
  value and `max_step` disagree, that is the one of the two the instance
  decides, the value first. `REQ-TYP-014 unit`
- Expansion happens in `iron-config` before validation. The project MUST
  equal the one with the same tags and commands written by hand, config hash
  included; no runtime crate knows a type exists. `REQ-TYP-015 unit`
- A type MAY contain derived tags and process generators. Substitution
  happens first, so `derived: "{instance}.current / {rated_current} * 100"`
  becomes an ordinary runtime expression.
- `iron explain` MUST answer for a type (parameters, tags, commands,
  instances) and an instance (parameter values, overrides, what it expands
  to), and the manifest MUST list both under `types` and `instances`, with
  the instance's name on each tag and command it expands to. `REQ-TYP-018 integration`
- Two instances of one type whose device addresses, two or more, are all the
  same MUST be a warning (IRON-W101): one device would show as two. A single
  shared address is not, since devices may share a sensor. A parameter that
  gives a device's address SHOULD have no default, so that a forgotten one
  is an error instead of another device's values. `REQ-TYP-028 unit`
- Changing a type re-expands every instance. Reporting the difference of the
  effective configuration, so that a one-line type edit reaching 40 pumps is
  reviewed as exactly that, MUST be part of `iron validate`.
  `REQ-TYP-016 integration pending`

A type can also come from an installed [package](packages.md), and is then used,
overridden, and extended like one of the project's own.

Why the rules are these is
[ADR 0049](../decisions/0049-device-types-expand-in-the-configuration-model.md).

## A screen for every instance

```yaml
dashboard:
  title: "{title}"
  widgets:
    - { type: status, tag: "{instance}.running", when_true: Running, when_false: Stopped }
    - { type: command_button, command: "{instance}.run", buttons: [{ value: true, label: Start }, { value: false, label: Stop }] }
    - { type: trend, tags: ["{instance}.current"] }
```

The section is a dashboard file's content
([visual-system.md](visual-system.md#custom-dashboards)). It is the screen of
each instance's area, and `{ type: faceplate, area: pump_01 }` places it on
another screen.

- An instance MUST get its type's `dashboard` exactly as if it were written
  in `config/dashboards/<instance>.yaml`; that file, when it exists, MUST
  win. A child type's `widgets` replace its parent's, and `dashboard: null`
  removes them. `REQ-TYP-025 unit`
- A widget whose tag or command the instance removed with `null` MUST be
  left off that instance's screen, a trend losing only that pen; any other
  unknown name stays an error. `REQ-TYP-026 unit`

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

Mapping rows to instances of device types (`--type-by "Equipment Type"`) is
not built.

## Standard library

`iron generate type NAME --starter STARTER` copies a starter into the project,
where it is the project's own file: `motor`, `centrifugal_pump`,
`valve_onoff`, `control_valve`, `tank`, `greenhouse_zone`. They are
conventions to copy and adapt, not certified equipment models; their
address offsets in particular are to be matched to the PLC's block.

- Every starter MUST validate with one instance and give every tag a value
  under `iron dev`. `REQ-TYP-017 integration`
