---
status: draft
type: spec
depends-on: [packages, protocol-drivers, api, agent-interface, security]
---

# Extending IRON

How other people's work joins IRON without changing IRON. There are three
doors and no plugin API; the reasons are
[ADR 0055](../decisions/0055-three-doors-and-no-plugin-api.md).

| You made | Door | Start from |
|---|---|---|
| A pump, a valve, a boiler: its values, alarms, screen, PLC block, tests | [Package](#a-package) | the [guide](../guides/packages.md) |
| A program that produces values: a driver, a calculation, a model | [Protocol](#a-protocol) | any MQTT, OPC UA, or Modbus library |
| A program that uses values: a report, a dashboard, an editor, an agent | [Interface](#an-interface) | [the HTTP API](api.md), `--json`, or MCP |

A value that is arithmetic over other tags needs no door: it is one `derived:`
line ([expressions.md](expressions.md)).

## A package

Text in a Git repository, copied into the project and reviewed as a diff. It
brings no program, and installing it runs nothing. All rules:
[packages.md](packages.md).

## A protocol

A program in any language serves its values, and IRON reads them as it reads a
device: a tag with a `source`, a type, a range, and alarms. MQTT suits most
programs ([protocol-drivers.md](protocol-drivers.md#mqtt)):

```yaml
dew_point:
  type: float32
  unit: "°C"
  range: [-40, 60]
  source: mqtt://broker/calc/greenhouse/dew_point
```

- The program runs under its own user and service. When it stops, its tags
  lose their quality by the same rules as a silent device's.
- It has only the rights the broker or the server it uses gives it, and none in
  IRON.

`REQ-EXT-001 integration retired` was the contract of a plugin port, which
IRON does not have.

## An interface

- **HTTP API**: values, history, alarms, the command journal, with a
  [read token](security.md#read-tokens) that can never write.
- **`--json`** on the commands of the CLI: the same answers for scripts and CI.
- **MCP**: the same operations for an agent
  ([agent-interface.md](agent-interface.md)).

## What stays stable

From 0.1 until 1.0, a minor version may change a contract and a patch version
may not. Every change that can break someone's work is in the changelog with
what to do about it.

| Contract | Checked by |
|---|---|
| The project's files, and with them packages; `iron:` in `package.yaml` names the oldest version that works | [conformance vectors](../../conformance/README.md) |
| The addresses of the protocols | the same |
| `/api/v1` | [api.md](api.md): its requirements and their tests |
| `--json` and MCP answers | their parity tests ([agent-interface.md](agent-interface.md)) |

Rust crates, stores on disk, and the browser code are private and may change in
any release.

## What has no door

- **Commands.** Only the Command Service writes, for a person who is logged in,
  a declared rule, or a schedule. Nothing runs before or after its checks.
- **The alarm state machine.** Nobody can suppress or acknowledge an alarm from
  outside its rules.
- **The inside of the process.** No native or WASM module is loaded.

`REQ-EXT-002 integration retired` was about WASM modules; the idea waits in
[deferred.md](../business/deferred.md).
