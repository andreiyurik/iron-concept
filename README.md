<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg">
  <img alt="IRON: a flat iron whose steam rises as quotation marks, and the line: SCADA you can git diff. Still a prototype." src="docs/assets/readme-hero.svg" width="880">
</picture>

**Supervisory SCADA with the developer experience of a modern web framework:
plain-text config in Git, one Rust binary, a live mimic editor in the browser.**

Designed to scale from a mini-PC at a pump station to a large plant.
Open source, no per-tag license.

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Status](https://img.shields.io/badge/status-prototype-orange.svg)](#what-works-today-and-what-does-not)
[![Docs](https://img.shields.io/badge/docs-start_here-brightgreen.svg)](docs/START-HERE.md)

[Try it](#try-it) · [What works](#what-works-today-and-what-does-not) ·
[How it works](#how-it-works) · [Docs](#documentation) ·
[Why IRON](docs/vision/problem.md) · [Compared honestly](docs/vision/honest-comparison.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-demo-dark.gif">
  <img alt="A recording of the mimic editor under iron dev: a pump is placed from the Objects palette, dragged across the pump station, bound to the tag pump_1.running, and the Changes panel shows the five lines the session added to the SVG file" src="docs/assets/screenshots/readme-demo.gif" width="880">
</picture>

<sub>The mimic editor under `iron dev`: place a pump, move it, bind it to a tag, and read the change as lines of the SVG file. Values are simulated.</sub>

<table>
<tr>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-run-dark.png">
  <img alt="The same pump station on the operator Mimics screen, with live simulated values" src="docs/assets/screenshots/readme-run.png" width="400">
</picture><br><sub>The same file on the operator's Mimics screen, values live (simulated).</sub></td>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-area-dark.png">
  <img alt="An area screen: one card per tag with value, unit, quality badge, and a sparkline" src="docs/assets/screenshots/readme-area.png" width="400">
</picture><br><sub>An area: a card per tag, its quality, and a sparkline of the last ten minutes.</sub></td>
</tr>
<tr>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-alarms-dark.png">
  <img alt="The alarm summary with unacknowledged alarms of priorities P1, P2, and P3" src="docs/assets/screenshots/readme-alarms.png" width="400">
</picture><br><sub>The alarm summary, ISA-18.2 priorities P1 to P3, with a per-alarm acknowledge.</sub></td>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-trends-dark.png">
  <img alt="Trends: four pens with their own axes and a legend with the latest values" src="docs/assets/screenshots/readme-trends.png" width="400">
</picture><br><sub>Trends: four pens, each on the axis of its unit.</sub></td>
</tr>
</table>

</div>

IRON monitors and records a site — a greenhouse, a pump station, a
plant — alarms on it, notifies people, and lets an operator (or a declared
rule) change a setpoint through one checked, journaled path. Control loops
and protection stay in the PLC and in hard-wired safety; IRON is
supervisory ([what IRON does not claim](docs/specs/security.md)).

**Status: prototype.** Everything below marked built is tested in CI on
simulated sources and an in-process Modbus device. IRON has not yet run
against a real PLC, and it has no measurements of its own performance. The
screenshots show simulated sources.

## Try it

There is no published release yet. On Debian or Ubuntu, the
[quickstart](docs/guides/quickstart.md) installs the `.deb` that CI builds
and runs the site as a service with a login. From source you need Rust (the
toolchain is pinned in `rust-toolchain.toml`) and Node 22 for the dashboard:

```bash
git clone https://github.com/andreiyurik/iron-concept.git && cd iron-concept
(cd ui && npm ci && npm run build)            # the dashboard, embedded into the binary
cargo install --locked --path crates/iron-cli # the one binary: iron

iron new demo --template greenhouse
cd demo && iron dev                           # → http://127.0.0.1:4000
```

`iron dev` runs the site on the simulator — no device, no Docker, no
database server, no login on loopback. You get 15 tags in three areas,
alarms, and two commands — a vent setpoint driven by a rule and grow lights
on a schedule.
Then:

- edit `config/tags/zone_1.yaml` and save — the dashboard follows without a
  restart; break it and the diagnostic (code, `file:line`, `hint:`) appears
  in the browser;
- send a vent command from the dashboard and watch it go sent → executed →
  confirmed against the simulator;
- `iron validate`, `iron test --sim`, and `iron explain zone_1.air_temperature`
  in another terminal.

Five minutes from `iron new` to a live dashboard is a **target**: the CI
end-to-end test runs this sequence and records its wall time
([cli.md](docs/specs/cli.md#iron-new)). Other screens: [overview](docs/assets/screenshots/overview.png),
[a faceplate](docs/assets/screenshots/faceplate.png),
[commands with a rule in manual](docs/assets/screenshots/commands.png),
[login](docs/assets/screenshots/login.png),
[tablet](docs/assets/screenshots/tablet.png) (`npm run screenshots` in `ui/`
regenerates them and the pictures above).

## What is different, and where to check it

| | Claim | Proof |
|---|---|---|
| **Text in Git** | The project is YAML files in `config/`; only `config/tags/` is required. Programs edit them losslessly, comments kept. The manifest an agent reads is derived from the validated project, never written by hand. | [config-lifecycle.md](docs/specs/config-lifecycle.md) · [agent-interface.md § manifest](docs/specs/agent-interface.md#one-manifest-intent-vs-fact) · [ADR 0014](docs/decisions/0014-config-edits-as-core-operations.md) · [ADR 0036](docs/decisions/0036-one-schema-for-config-files.md) |
| **An agent interface with no model inside** | `iron agent mcp` serves `validate`, `explain`, `generate`, `edit`, `package`, `test`, `review`, `site`, and `probe` to any agent; each answers exactly what the CLI prints with `--json` (tested for every tool). IRON calls no model, and no agent tool can send a command or acknowledge an alarm. | [agent-interface.md](docs/specs/agent-interface.md) · [ADR 0011](docs/decisions/0011-ai-native-surface.md) |
| **One writer** | Only the Command Service writes, only to commands declared in `config/commands/`, after role, limits, `max_step`, cooldown, and manual-mode checks and a journal entry. A rule or a schedule is an automatic operator that takes the same checks. CI fails a change that gives a READ-path crate a way to write. | [read-write-separation.md](docs/specs/read-write-separation.md) · [command-path.md](docs/specs/command-path.md) · [ADR 0031](docs/decisions/0031-the-first-write-path.md) · [ADR 0039](docs/decisions/0039-the-automatic-operator.md) |
| **Installs like a system service** | A `.deb` with a systemd unit: watchdog restart, start ordered after the clock is set, a copy of the stores before every upgrade for rollback. CI installs, restarts, upgrades, rolls back, and purges it on amd64. | [deployment.md § the package](docs/specs/deployment.md#the-package) · [ADR 0038](docs/decisions/0038-debian-package-and-systemd.md) |
| **Commissioning tools** | `iron probe` reads an unknown Modbus device (read function codes only) and finds the byte order from a value on its display; `iron generate from-io-list` turns the engineer's IO spreadsheet into tags; templates start a site that already validates and simulates. | [ADR 0037](docs/decisions/0037-commissioning-probe.md) · [cli.md § generate](docs/specs/cli.md#iron-generate) · [device-types.md](docs/specs/device-types.md) |

Apache 2.0, no per-tag pricing. Where Ignition, UMH, or the incumbents are
ahead today is in the [honest comparison](docs/vision/honest-comparison.md).

## What works today and what does not

| Area | State |
|---|---|
| `iron new`, `dev`, `validate`, `test --sim`, `explain`, `generate`, `edit`, `review`, `probe`, `site`, `user`, `token`, `agent mcp` | Built |
| Modbus TCP polling, scaling, quality, deadband, a disk buffer across restarts | Built; tested against an in-process device and the simulator |
| Historian (SQLite), ISA-18.2 alarm journal, Telegram notifications with escalation | Built; Telegram tested against a fake Bot API, the real bot is a [manual check](docs/guides/telegram-notifications.md) |
| Command path: checks, append-only journal, read-back confirmation, rules, schedules, manual mode | Built |
| Logins, four roles, sessions, HTTPS off loopback | Built |
| `.deb` for amd64 | Built; install, watchdog, upgrade, and rollback tested in CI |
| `.deb` for arm64 (Raspberry Pi) | Package built in CI; not yet installed on ARM hardware |
| Control-room shell: top bar, alarm banner and summary, uPlot trends, faceplate, light and dark | Built; browser tests run in CI on simulated sources ([visual-system.md](docs/specs/visual-system.md#the-shell-and-its-screens)) |
| Mimic editor under `iron dev`: binding table, Objects palette, undo that restores the file byte for byte | Built, for the engineer role under `iron dev` only; its edits go through the core edit operations into the mimic's SVG file ([visual-system.md § layer 3](docs/specs/visual-system.md#layer-3--visual-editor), [editor-ux.md](docs/vision/editor-ux.md)) |
| Standard symbol library and the design system it is drawn on | Built ([symbols](docs/specs/visual-system.md#the-standard-symbol-library), [design system](docs/vision/editor-ux.md#the-design-system)) |
| Device types: one YAML file describes a pump, one line creates each instance; parameters, inheritance, overrides, six starter types | Built ([device-types.md](docs/specs/device-types.md)); no diff of the effective configuration yet |
| Packages: a device type with its screen, PLC block, and tests, installed from a Git repository or a directory into the project's own Git; no registry | Built, with one example package; tested on local repositories only ([packages.md](docs/specs/packages.md), [guide](docs/guides/packages.md)) |
| Dashboards from YAML: a list of widgets per screen, one screen per device type, faceplates, command buttons behind the confirm step | Built, tested on simulated sources ([visual-system.md](docs/specs/visual-system.md#custom-dashboards)); no gauges, bars, or tables yet |
| Editor: device-type instances, pipes that route themselves, the tag table, a changes view against Git HEAD | Not built ([editor.md § progress](docs/vision/editor.md#phase-1--progress)) |
| Editor: any test by an automation engineer, measurements on a tablet | Not done; the frame-time and release-to-ready numbers are targets ([editor.md](docs/vision/editor.md#phase-1--progress)) |
| A real PLC or a real site | Not yet: no run against real hardware |
| Long unattended run | A soak harness runs the `.deb` in an x86_64 VM ([testing.md](docs/specs/testing.md#soak)); no 72 h run has passed yet |
| Performance and scale | Not measured; the design target is 100,000 tags ([architecture.md § scaling design](docs/specs/architecture.md#scaling-design)), and every number in the specs is a **target** |
| Siemens S7 driver: DB, M, I, Q addresses, commands with read-back | Built; tested against a Snap7 server, not yet against a PLC ([spec](docs/specs/protocol-drivers.md#siemens-s7)) |
| OPC UA client: subscriptions, commands, encryption with a pinned certificate | Built; tested against two software servers, not yet against a PLC ([spec](docs/specs/protocol-drivers.md#opc-ua)) |
| MQTT client: sensors and gateways through the site's broker, silent devices found out, commands confirmed by feedback | Built; tested against Mosquitto, not yet with a real device ([spec](docs/specs/protocol-drivers.md#mqtt)) |
| Modbus RTU: many devices on one RS-485 port, or RTU over TCP | Built; tested on pseudo-terminals and against diagslave, not yet on a real RS-485 bus ([spec](docs/specs/protocol-drivers.md#modbus-rtu)) |
| EtherNet/IP driver | Not built |
| `iron deploy`, `iron field`, `iron diff` | Specified, not built |
| Plant tier (remote edges, NATS JetStream, TimescaleDB) and cloud instance | Not built — [deferred](docs/business/deferred.md) with the trigger that brings each back |
| PLC logic in Structured Text | Checked with the tags and executed in `iron test --sim`; never run on a real PLC — [plc-logic.md](docs/specs/plc-logic.md) |
| PLC runtime | Exploration only, not committed scope — [plc-runtime.md](docs/specs/plc-runtime.md) |

What comes next, and why in that order: [roadmap](docs/business/roadmap.md).

## How it works

From YAML in Git to a browser: the validator is the gate, and one process
runs what passed it.

![From config/ in Git through iron validate to one iron server process and the browser](docs/assets/yaml-to-dashboard.svg)

The one way IRON writes to a device — the same road for a person and a rule:

![The command path: operator or rule, Command Service checks, journal, edge executor, Modbus write, read-back, CONFIRMED](docs/assets/command-path.svg)

The pieces, and what is not built:

![IRON architecture: one binary with a READ path and a WRITE path, the configuration crates, packaging, and what is not built](docs/assets/architecture.svg)

The crates and their boundaries are listed in [AGENTS.md](AGENTS.md#code);
the system view is [architecture.md](docs/specs/architecture.md).

## Documentation

- [Start here](docs/START-HERE.md) — routes for a farmer, an engineer, a developer, and an LLM
- [Specs](docs/specs/) — normative; every MUST is numbered in [requirements.md](docs/requirements.md) with the test that proves it
- [Decisions](docs/decisions/) — one ADR per decision, with the options rejected
- [Conformance vectors](conformance/README.md) — the inputs and exact outputs the code is tested against
- [Examples](examples/) — greenhouse, pump station, boiler; each is also a template
- [Quickstart](docs/guides/quickstart.md) · [Hardware guide](docs/guides/hardware.md) · [Reading the logs](docs/guides/reading-the-logs.md) · [Telegram](docs/guides/telegram-notifications.md) · [Packages](docs/guides/packages.md) · [Working with an agent](docs/guides/working-with-an-agent.md) · [CODESYS](docs/guides/codesys.md)
- [Who it is for](docs/vision/personas.md) · [Beliefs](docs/vision/beliefs.md) · [Roadmap](docs/business/roadmap.md) · [Deferred](docs/business/deferred.md)

## Honest by policy

Every performance number in this repository is a cited external benchmark
or labeled a **target**; IRON has none of its own yet. If you find
marketing where engineering should be, open an issue — it is a bug.

## Contributing

The most useful contributions now are a challenge to the architecture, what
the factory floor knows that the specs miss, or one requirement implemented
with its test. [CONTRIBUTING.md](CONTRIBUTING.md) has the path.

## License

[Apache 2.0](LICENSE).

## The name

IRON is a flat iron because it presses a site into text files, and because the
pun was free; the steam is in air quotes for a reason. The mark in
[`docs/assets/iron-mark.svg`](docs/assets/iron-mark.svg) is drawn over the
`ironing` icon of [Tabler Icons](https://github.com/tabler/tabler-icons)
(MIT, Copyright (c) 2020-2026 Paweł Kuna); the notice is in
[`ui/THIRD-PARTY.md`](ui/THIRD-PARTY.md). It appears in the README and the
docs only, never on an operator screen.
