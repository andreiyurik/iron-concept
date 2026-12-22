# Example: Booster Station

Two pumps from one package. `packages/protected_pump/` was put there by
`iron package add ../protected_pump`; `config/tags/pumps.yaml` creates each
pump in one line, and `plc/ps_plc/station.st` runs the package's function
block once per pump and stops both on high pressure until both run commands are
withdrawn. **Status: `iron validate`
accepts it and `iron test --sim` runs it in simulated time. It has not run on
a real PLC; addresses, times, and limits are placeholders.**

```bash
iron package list
iron explain pump_1
iron test --sim          # two scenarios of the station, five of the package
```

How to install, adapt, and update a package:
[packages](../../docs/guides/packages.md).
