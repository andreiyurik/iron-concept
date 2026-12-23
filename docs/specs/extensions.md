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
| A program that produces values: a driver, a calculation, a model | [Protocol](#a-protocol) | the [guide](../guides/extend-iron.md) |
| A program that uses values: a report, an editor, an agent | [Interface](#an-interface) | the [guide](../guides/extend-iron.md#a-program-that-reads-the-site) |

A value that is arithmetic over other tags needs no door: it is one `derived:`
line ([expressions.md](expressions.md)).

## A package

Text in a Git repository, copied into the project and reviewed as a diff. It
brings no program, and installing it runs nothing. All rules:
[packages.md](packages.md).

## A protocol

A program in any language serves its values, and IRON reads them as it reads a
device, always as the client: a tag with a `source`, a type, a range, and
alarms. The [guide](../guides/extend-iron.md#a-program-that-gives-values) has a
complete program.

- The program runs under its own user and service, and IRON neither starts nor
  installs it.
- When it stops, its tags lose their quality by the rules of its protocol; for
  MQTT those are `availability` and `max_age`
  ([MQTT](protocol-drivers.md#mqtt)).
- It issues no command through IRON. It is trusted all the same: a driver
  writes to its device itself, and its value can start a rule that reads it.
  The site limits it with the rights of its user on the broker or server.

`REQ-EXT-001 integration retired` was the contract of a plugin port, which
IRON does not have.

## An interface

- **HTTP API**: values, history, alarms, the command journal, with a
  [read token](security.md#read-tokens) that can never write. For programs on a
  server: a browser page of another origin and a token on the WebSocket are
  refused.
- **`--json`** on the commands that answer about a project or a site.
- **MCP**: the same operations for an agent
  ([agent-interface.md](agent-interface.md)).
- A tool changes a project only through `iron edit`, `iron generate`, `iron
  package`, or MCP, never by writing the YAML itself.

## What stays stable

| Contract | Before 1.0 |
|---|---|
| `/api/v1` | fields are only added; anything else becomes `/api/v2` (`REQ-API-001`) |
| The project's files, and with them packages; `iron:` in `package.yaml` names the oldest version that works | a minor version may change them, a patch version may not |
| The addresses of the protocols | the same |
| `--json` and MCP answers | the same |

A change that can break someone's work is in the changelog of its release with
what to do about it. Tests hold the files and addresses
([conformance vectors](../../conformance/README.md)); for the API and the
answers it is a rule of review.

Rust crates, stores on disk, and the browser code are private and may change in
any release.

## What has no door

- **Widgets and notification channels.** They are part of IRON's binary
  ([deferred.md](../business/deferred.md)).
- **Commands.** Only the Command Service writes, for a person who is logged in,
  a declared rule, or a schedule. Nothing runs before or after its checks.
- **The alarm state machine.** Nobody can suppress or acknowledge an alarm from
  outside its rules.
- **The inside of the process.** No native or WASM module is loaded.

`REQ-EXT-002 integration retired` was about WASM modules; the idea waits in
[deferred.md](../business/deferred.md).
