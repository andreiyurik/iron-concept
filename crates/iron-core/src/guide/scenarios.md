# Test scenarios (`test/sim/scenarios/*.yaml`, optional)

A timeline the simulator plays in computed time, and what must hold at given
moments. `iron generate scenario NAME` writes a small one that passes;
`iron test --sim` runs them all.

```yaml
name: tank_drains
timeline:
  - t: 0s
    set: { station.tank_level: 50, pump_1.fault: false }   # what the devices measure
  - t: 10s
    set: { station.tank_level: 8 }
assertions:
  - at: 5s
    expect: { station.tank_level.low: normal }
  - at: 15s
    expect: { station.tank_level.low: active, pump_1.fault: false }
```

- `set` gives a tag a value from then on. A derived tag, or one a PLC program
  computes, cannot be set.
- `expect` takes a tag with its value, or an alarm (`AREA.TAG.ALARM`) as
  `active`, `normal`, or `suppressed`. An alarm with `on_delay` is active only
  after it.
- `suppressed`: the limit is crossed, but `suppressed_when` keeps the alarm from
  the operator. It lasts one more `on_delay` after the condition ends, then the
  alarm is `active`. A condition that reads a tag with no value does not
  suppress: `set` its tags too.
- With a program under `plc/`, `command: { pump_1.run: true }` in the timeline
  sends a command to it, and the tags no `set` has named follow their
  `simulate:`. Without one, a command is an error and a tag has no value until
  it is set.
- A command's `rules:` do not run in a scenario; `iron dev` shows them.
- When a scenario fails, decide which is wrong, the configuration or the
  expectation. Never weaken a scenario to make it pass.
