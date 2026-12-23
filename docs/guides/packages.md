---
status: draft
type: guide
---

# Use a package, and make one

A package brings a device type with its screen, its PLC block, and its tests.
The rules are in [packages.md](../specs/packages.md). The commands below use
the example [protected_pump](../../examples/protected_pump/README.md) from a
directory; a Git address with `--at v1.2.0` works the same way.

## Install it and create two pumps

```bash
cd my_station                                       # beside protected_pump/
iron package add ../protected_pump --dry-run        # read the diff first
iron package add ../protected_pump                  # asks first: it has commands
iron explain protected_pump                         # its parameters
```

One line per pump, in any file of `config/tags/`:

```yaml
instances:
  pump_1: { type: protected_pump, title: Pump 1, plc: ps_plc, signals: 0x0000, current: 0x0010, controls: 0x0000 }
  pump_2: { type: protected_pump, title: Pump 2, plc: ps_plc, signals: 0x0008, current: 0x0012, controls: 0x0002, rated_current: 18.0 }
```

Each pump now has its tags, alarms, commands, and a screen. If the PLC
program is in the project too, call the package's block once per pump in your
`PROGRAM`, as
[station.st](../../examples/booster_station/plc/ps_plc/station.st) does. Then:

```bash
iron validate
iron test --sim      # your scenarios, then the package's own
iron review          # what can move equipment
```

Commit `packages/` with the rest.

## Make it fit

Do not edit files under `packages/`: the next update would lose the change,
and `iron validate` warns about it (IRON-W170). Instead:

- one pump differs: override it on the instance,
  `tags: { motor_current: { alarms: { high: { limit: 13 } } } }`;
- all your pumps differ: write `config/types/our_pump.yaml` with
  `extends: protected_pump` and only the differences.

## Update

```bash
iron package update protected_pump --at v1.3.0 --dry-run
iron package update protected_pump --at v1.3.0
```

Read `equipment` before the diff: it names every command, limit, and block
that changes on your pumps. If a new parameter is required, the update is
written and `iron validate` points at each instance to complete.

## Make a package

1. Start a project: `iron new protected_pump --template blank`.
2. Add `package.yaml` with `name: protected_pump`.
3. Write the type in `config/types/protected_pump.yaml`. Make a parameter of
   everything that differs between sites: the connection, addresses, ratings.
4. Put blocks directly in `plc/`, and a small program that runs one device in
   `plc/bench/`.
5. Declare one instance in `config/tags/`; without it nothing checks the type.
6. Write scenarios for what must never break: each trip, and that a reset
   does not restart the motor.
7. `iron validate && iron test --sim`, commit, tag, push.
