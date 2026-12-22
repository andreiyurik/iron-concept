# Device types (`config/types/<name>.yaml`)

Two or more of the same equipment: describe it once as a type, then write one
line per device under `instances:` in any file of `config/tags/`. Read the
project's own types first (`iron explain TYPE` lists parameters and
instances).

```yaml
# config/types/pump.yaml: the file name is the type's name
params:
  plc: { type: text }                  # no default: required
  base: { type: integer }              # number, integer, bool, or text
  rated_current: { default: 12.0 }
tags:
  running: { source: "modbus://{plc}/discrete/{base}", type: bool }
  current:
    source: modbus://{plc}/input/{base + 0x10}
    type: float32
    unit: "A"
    range: [0, "{rated_current * 8}"]
    alarms:
      high: { limit: "{rated_current * 1.1}", priority: 2, message: "{instance}: overcurrent" }
commands:                              # expands into commands, never into tags
  run: { target: "modbus://{plc}/coil/{base}", type: bool, feedback_tag: "{instance}.running" }
```

```yaml
# config/tags/pumps.yaml
instances:
  pump_01: { type: pump, plc: plc_01, base: 0x0100 }       # gives pump_01.running, pump_01.current, pump_01.run
  pump_02:
    type: pump
    plc: plc_01
    base: 0x0200
    tags: { current: { alarms: { high: { limit: 21 } } } }  # this pump only; null removes an entry
```

- `{…}` holds an expression over the parameters and `instance`, nothing else.
  Quote a value that starts with it, and any inside `{ }` or `[ ]`. Name a
  tag of the same device `{instance}.<tag>`, with the braces.
- What all devices share goes into the type; what one device differs in goes
  into its instance. A tag only one device has is written by hand under that
  instance's name as the area.
- `extends: pump` starts a type from another and overrides the same way.
- After a change to a type, `iron explain --effective INSTANCE` shows what
  one device became.
