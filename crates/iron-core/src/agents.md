# IRON project — conventions for agents

This is an IRON project: supervisory SCADA configured as text in Git. The
YAML under `config/` is the plant's intent; the `iron` CLI checks it. These
conventions hold for any agent, and for any new person on the project.

## The one rule

Run `iron validate` after every change and fix what it reports before you
stop. A diagnostic carries a stable `code`, the file, the YAML path, a
line/column range, a `message` (what is wrong), and a `hint` (what to do) —
read it as the next instruction. `iron validate --json` gives the same report
as JSON. By design nothing is meant to reach a plant without passing the
validator, and no mode relaxes a check.

## Where things live

```
config/
  tags/          READ: what the plant measures — the only required directory
  commands/      WRITE: what an operator may change — always separate from tags/
  connections.yaml  host aliases and protocol parameters (optional)
test/
  sim/scenarios/ simulation timelines; run them with `iron test --sim`
```

A project containing only `config/tags/` is complete. Add the other parts
only when the site needs them; never add a file nothing requires.

## Tags (`config/tags/*.yaml`)

The top-level key is the area; each key under it is a tag, addressed as
`area.tag`:

```yaml
zone_1:
  air_temperature:
    source: modbus://gh-node-1/holding/0x0000
    type: float32
    unit: "°C"
    scan_rate: 5s
    deadband: 0.3
    range: [-10, 60]
    alarms:
      low:
        limit: 8
        priority: 2
        message: "Zone 1 air temperature low"
```

- A tag has exactly one of `source` (a URI: `modbus://`, `sim://`, …) or
  `derived` (an expression over other tags).
- Fields: `source`, `derived`, `type`, `unit`, `description`, `scan_rate`,
  `deadband`, `range`, `scaling`, `signal`, `alarms`. Anything else is an
  error.
- Modbus addresses are zero-based offsets (`holding/0x0000`), not datasheet
  numbers (`40001`).
- No implicit scaling: a raw value becomes an engineering value only through
  an explicit `scaling`. `range` says what is plausible; it converts nothing.
- Alarm limits lie inside `range` and keep their order
  (`low_low` < `low` < `high` < `high_high`). Every alarm has a `priority`
  (1–4) and a `message`. Alarms never act — they only inform.
- `sim://` is a simulated source for development; it never reaches a PLC.
  Generators: `sine:<min>:<max>:<period>`, `walk:<start>:<step>[:<min>:<max>]`,
  `step:<before>:<after>:<at>`, `cycle:<dwell>:<v1>:<v2>[:<v>…]`. Durations
  are `500ms`, `60s`, `1m`; `step` and `cycle` values are all numbers or all
  `true`/`false`, matching the tag `type`.

## Commands (`config/commands/*.yaml`)

The only path that writes to equipment. A command needs a `target` and a
`type`; it may add `limits`, `max_step`, `requires_role`, and a
`feedback_tag` that reads back what happened. A tag never has a `target`; a command is never a tag. An
agent never issues commands — it may only propose command specs for a human
to review.

## The file format

Plain YAML, restricted: block and one-line flow mappings and sequences,
plain and quoted scalars, comments. No anchors, aliases, merge keys, tags,
block scalars (`|`, `>`), or multiple documents — `iron validate` rejects
them. Keep comments: they are part of the configuration's history.

## Commands to run

```
iron validate [--json]   check every spec against its invariants
iron test --sim          run every simulation scenario
iron explain TAG         where a tag comes from, what reads it, who owns it
iron explain --area AREA everything about one area, and only names from others
iron generate from-io-list FILE --map "…"   import an IO list into config/tags/
iron agent mcp           the same validate, explain, generate as MCP tools over stdio
```
