# Example package: Protected Pump

A pump on a motor starter as an IRON package: one device type with its tags,
alarms, commands, and screen (`config/types/`), the function block that
protects it (`plc/protected_pump.st`), and the scenarios that prove both. The
block stops the pump on dry run (2 s), overcurrent (2 s), or a starter that
does not close (3 s), latches the fault, and never restarts on a reset.

**Status: `iron validate` accepts it and `iron test --sim` runs its scenarios
in simulated time. It has not run on a real PLC; times, limits, and address
offsets are placeholders.** The PLC and hard-wired circuits protect the
motor; a passing scenario does not.

The directory is a complete project, the bench: `config/tags/bench.yaml` has
one pump and `plc/bench/` runs it. Installed elsewhere, only the types and
the files directly in `plc/` are used; the bench stays its test.

```bash
iron test --sim examples/protected_pump
cd my_station && iron package add ../protected_pump
```

The example `booster_station` uses it for two pumps. How packages work:
[packages guide](https://github.com/andreiyurik/iron-concept/blob/main/docs/guides/packages.md).
