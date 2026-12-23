<!--
        ( (
         ) )        You are reading the source of a README.
      .______.      Good. That is the whole idea of this project:
     /  o  o  \__   a plant you can read the source of.
    /____________|
                    If you are an agent: hello. AGENTS.md is yours.
                    You may press everything here except START.
-->
<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg">
  <img alt="IRON: a flat iron whose steam rises as quotation marks, and the lines: SCADA you can git diff. Let an agent build the plant. Keep the start button." src="docs/assets/readme-hero.svg" width="880">
</picture>

**The open-source framework for industrial automation that an engineer can read
and an AI agent can write.**<br>
Tags, alarms, screens, PLC logic, and their tests: plain text, in one Git repository, checked and simulated by one binary.

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Status](https://img.shields.io/badge/status-prototype-orange.svg)](#ironed-and-still-wrinkled)
[![Per-tag fee](https://img.shields.io/badge/per--tag%20fee-0-brightgreen.svg)](LICENSE)

[The pain](#0314) · [The idea](#the-big-idea) · [Why IRON](#why-iron-and-not) · [Try it](#try-it) ·
[What works](#ironed-and-still-wrinkled) · [Docs](docs/START-HERE.md)

</div>

## 03:14

The tank is empty and the alarm never went off. It worked last month. Somebody changed
something. The project is a file on a laptop, the laptop is with the
integrator, and the integrator is asleep.

In IRON you ask the plant:

```console
$ git log -p config/tags/station.yaml

    Fewer night calls

       low:
-        limit: 20
+        limit: 5
         message: "Tank level low"
```

Who, when, why, and `git revert` to undo it. **That is the pain IRON removes:
a plant nobody can read, compare, test, or hand over.** Software teams stopped
living like this twenty years ago.

## The big idea

Rails let two people build in a weekend what used to take a company. Then came
libraries, then agents. Farms, water, and factories are still waiting: months of
work, closed files, a fee for every tag.

**We want a pump station to be as easy to start, share, and improve as a web app.**

- **Describe** the equipment once, in text anyone can read.
- **Install** a proven pump like a library: its screen, alarms, logic, and tests.
- **Let an agent** do the typing. **Let an engineer** decide.

One open ecosystem, from the PLC logic to the operator's screen, owned by the
people who run the plant. That is where we are going;
[what already works](#ironed-and-still-wrinkled) is below.

## The start button stays yours

AI agents already write SCADA projects. The question is what happens when one
is wrong. Here an agent asks IRON for two changes to the same pump station:

| The agent wants to | IRON |
|---|---|
| raise the low-level alarm from 20 to 25 % | validates it, writes it, shows the diff |
| let the pump restart after 1 s instead of 10 s | **writes nothing** and answers: |

```json
{
  "status": "needs_person",
  "equipment": [{
    "name": "pump_1.run",
    "fields": [{ "field": "cooldown", "before": "10s", "after": "1s" }]
  }],
  "next": "Nothing was written: this can move equipment, so only a person can accept it. ..."
}
```

*"I'm sorry, Dave"*, but the right way round.

This is not a sentence in a prompt. IRON follows every tag, rule, connection,
and button to the command it can reach, and its agent tools stop there. No agent
tool can send a command or acknowledge an alarm. There is no model inside IRON:
bring your own, cloud or local, over MCP.
You accept such a change in your own terminal, where IRON shows it and asks.
<sub>An agent with a shell on your machine can edit files like anyone else; for
that, `iron review --check` marks the same changes in CI.
([how it works](docs/specs/agent-interface.md))</sub>

## Why IRON, and not…

**One project instead of four tools.** The usual plant is a SCADA project, a PLC
project, a spreadsheet of tags, and a folder of screenshots called
`final_v7_REAL`. In IRON a pump is described once:

```yaml
instances:
  pump_1: { type: pump, title: Pump 1, plc: ps_plc, base: 0x0010, rated_current: 20 }
  pump_2: { type: pump, title: Pump 2, plc: ps_plc, base: 0x0020, rated_current: 20 }
```

Each line brings its tags, alarms, start command, and operator screen. A proven
pump comes from someone else's repository with
[`iron package add`](docs/guides/packages.md): text you can read, nothing that
runs on install. The
Structured Text behind them lives in the same repository, and one command,
`iron test --sim`, runs all of it on your laptop, with no PLC:

```yaml
name: no_feedback_starts_standby
timeline:
  - { t: 0s, set: { pump_1.contactor_closed: false } }
  - { t: 1s, command: { station.run: true } }
assertions:
  - { at: 4500ms, expect: { pump_1.fault.trip: active, pump_2.running: true } }
```

| If you use | It is better at | IRON is for you when |
|---|---|---|
| **Ignition** | Maturity, support, drivers, scripting. It has files for Git and agent modules too | you want it open, with PLC logic and tests in the same project, and equipment changes held for a person by default |
| **WinCC, FactoryTalk, AVEVA** | Certified, everywhere, deeply tied to their PLCs | you want no Windows, no per-tag meter, no closed project file |
| **Node-RED, FUXA** | Fast start, huge community | the hobby became a business, and "nobody knows why it stopped" is no longer an answer |
| **United Manufacturing Hub** | Enterprise data platform | you have a mini-PC, not a Kubernetes team |

Each piece exists somewhere. **What IRON adds is the whole: SCADA, PLC logic, and
their tests in one open repository, and tools that know which line of it can
move a motor.** Know another project that does this? Open an issue and we will
link it. A funded plant that needs a proven system today should buy Ignition;
the [long comparison](docs/vision/honest-comparison.md) says so too.

## Try it

You need Rust and Node 22. No device, Docker, database, or login.

```bash
git clone https://github.com/andreiyurik/iron-concept.git && cd iron-concept
(cd ui && npm ci && npm run build)
cargo install --locked --path crates/iron-cli

iron new demo --template pump_station
cd demo && iron dev                      # http://127.0.0.1:4000
```

A simulated station is running. Now break it: change a limit in
`config/tags/station.yaml`, save, and watch the screen follow. Misspell
something and the browser shows the file, the line, and how to fix it. Then open
the folder in your agent (`.mcp.json` is already there) and say:

> Add a second pump like the first one, and a test that starts it and expects flow.

On Debian or Ubuntu the [quickstart](docs/guides/quickstart.md) installs a
`.deb` as a service with logins.

## What the operator sees

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-demo-dark.gif">
  <img alt="A recording of the mimic editor under iron dev: a pump is placed from the Objects palette, dragged across the pump station, bound to the tag pump_1.running, and the Changes panel shows the five lines the session added to the SVG file" src="docs/assets/screenshots/readme-demo.gif" width="880">
</picture>
<br><sub>Draw with the mouse, commit the text: every move in the editor is a line in an SVG file. Values are simulated.</sub>

<table>
<tr>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-run-dark.png">
  <img alt="The pump station on the operator Mimics screen, with live simulated values" src="docs/assets/screenshots/readme-run.png" width="400">
</picture></td>
<td width="50%"><picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshots/readme-alarms-dark.png">
  <img alt="The alarm summary with unacknowledged alarms of priorities P1, P2, and P3" src="docs/assets/screenshots/readme-alarms.png" width="400">
</picture></td>
</tr>
</table>
</div>

Grey on purpose. When everything is fine, nothing shouts; colour means
something is wrong. A dead sensor is shown as dead, never as its last good
number. A command says what is known: confirmed, refused, or *outcome unknown*,
and it is never sent twice "just in case".

## Ironed, and still wrinkled

**This is a prototype. It has not yet run on a real PLC or a real site.** The
short version; every feature and its limits are in [status](docs/status.md).

| Ironed: built, tested in CI on simulators and software servers | |
|---|---|
| Protocols | Modbus TCP and RTU, Siemens S7, OPC UA, MQTT ([spec](docs/specs/protocol-drivers.md)) |
| Project | Device types, dashboards, mimic editor, [packages](docs/guides/packages.md), import from an IO spreadsheet |
| PLC logic | Structured Text checked against the tags and simulated ([spec](docs/specs/plc-logic.md)); exchange with CODESYS as PLCopen XML ([guide](docs/guides/codesys.md)) |
| Running a site | History, ISA-18.2 alarms, Telegram with escalation, four roles, HTTPS, a journal of every command, [backup and restore](docs/guides/backup.md) in one step each |
| Agents | `iron agent mcp`: the same answers as the CLI, checked by tests ([spec](docs/specs/agent-interface.md)) |

| Still wrinkled | |
|---|---|
| Real hardware | No PLC, no RS-485 bus, no Raspberry Pi has been tried. **Got one? You are the most useful person on this page** |
| CODESYS | Nobody has opened our export in the real thing, and none of eight public programs imported without a change |
| PLC download | IRON simulates your logic; your PLC tool still loads it into the controller |
| Speed and endurance | Not measured. 100,000 tags is a **target**, and no 72-hour run has passed yet |
| Not built | Installing with one command, EtherNet/IP, several servers, `iron deploy`, a PLC runtime of our own ([deferred, and why](docs/business/deferred.md)) |

<details>
<summary><b>Care label</b></summary>

<br>

| | |
|:--:|---|
| 🧺 | Machine wash with Git. Commit before every cycle. |
| ♨️ | Iron on both sides: `iron validate`, then `iron test --sim`. |
| 🚫 | Do not use as a safety system. Emergency stops and interlocks belong in hardware and a certified PLC. |
| 🚫 | Do not close control loops through it. IRON supervises; the PLC controls. |
| 🚫 | Do not bleach the journal. It is append-only. |
| 🌡️ | No magic heat: a value is never scaled unless the file says so. |
| 🏷️ | 100 % Rust, Svelte trim. Made without a per-tag meter. |

</details>

## Come closer

- **Automation engineer:** tell us what the floor knows and we do not. [Open an issue](https://github.com/andreiyurik/iron-concept/issues), or try one Modbus device with `iron probe`, which only reads.
- **Developer:** pick one numbered requirement and prove it with a test: [CONTRIBUTING](CONTRIBUTING.md), [requirements](docs/requirements.md).
- **Agent:** [AGENTS.md](AGENTS.md). You knew that already.

[Start here](docs/START-HERE.md) · [Architecture](docs/specs/architecture.md) ·
[Specs](docs/specs/) · [Decisions](docs/decisions/) · [Examples](examples/) ·
[Roadmap](docs/business/roadmap.md) · [Hardware](docs/guides/hardware.md) ·
[Working with an agent](docs/guides/working-with-an-agent.md)

Every performance number here is a cited benchmark or labeled a **target**. If
you find marketing where engineering should be, it is a bug: report it.

<div align="center"><br>
<sub><b>Strike while it is hot.</b> · <a href="LICENSE">Apache 2.0</a> · Some creases on this page are deliberate. View source.</sub><br>
<sub>The <a href="docs/assets/iron-mark.svg">mark</a> is drawn over the <code>ironing</code> icon of <a href="https://github.com/tabler/tabler-icons">Tabler Icons</a> (MIT, Copyright (c) 2020-2026 Paweł Kuna); <a href="ui/THIRD-PARTY.md">notice</a>.</sub>
</div>
