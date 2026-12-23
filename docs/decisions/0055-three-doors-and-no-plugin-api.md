---
status: proposed
type: decision
---

# ADR 0055 — Three Doors for Other People's Work, and No Plugin API

Replaces the mechanisms of [ADR 0008](0008-extensions-beyond-elixir.md) (WASM
modules, plugins over NATS). Its principle stays: nobody needs the core's
language to extend IRON.

## Context

Rails grew because a gem is one idea: one way to make it, find it, install it,
and rely on it. IRON needs the same, with one difference: a gem runs inside the
application with all its rights, and here that would put a stranger's code
beside a motor. The specified plugin system (a plugin port, broker
credentials, two SDKs, trust tiers, WASM) was large, not built, and had no
users.

## Decision

Other people's work enters by one of three doors. Each is a contract that
exists already and that IRON itself or its users depend on every day.

| Door | For | The contract | Runs in IRON |
|---|---|---|---|
| **Package** | equipment: types, screens, PLC blocks, tests | the project's own files ([packages.md](../specs/packages.md)) | text IRON checks, no program |
| **Protocol** | values: a driver, a calculation, a model, a gateway | MQTT, OPC UA, or Modbus, with IRON as the client | nothing: a separate program |
| **Interface** | tools: reports, editors, agents | HTTP API with a read token, `iron … --json`, MCP | nothing: a separate program |

- **The core uses the same doors.** A starter pump has the form of a package's
  pump, the operator screen reads the same HTTP API, and the CLI and MCP share one
  registry. What we cannot build through a door is a defect of the door.
- **No door gives a program the right to issue a command through IRON.** A
  package that can move equipment waits for a person, and a read token cannot
  write.
- **A program is still trusted with what it touches.** A driver speaks to its
  device itself, and a value steers the rules a person has let read it. IRON
  shows when the program is gone; it cannot tell when it lies.
- **A program is not installed by a package.** It has its own installer and its
  own service. A package may say in its README which program it needs.
- **Compatibility is a promise per door**, in
  [extensions.md](../specs/extensions.md#what-stays-stable).

## Alternatives

- **An HTTP or socket port that accepts values.** Simple for one computer
  without a broker, but a new way for wrong values to enter. It waits in
  [deferred.md](../business/deferred.md) for a program that no protocol suits.
- **Plugins loaded into the process**, native or WASM. Fast and convenient, and
  a fault or an attack is then inside the program that sends commands.
- **An SDK per language.** Every language already has an MQTT client.
- **A registry.** Git addresses work without one; an index waits for something
  to index.

## Trade-offs

- A small calculation that an expression cannot do needs an MQTT broker.
- A dashboard in the browser needs its own server, and a token polls: neither
  another site's page nor a token may use the WebSocket.
- Package names are one flat list: a project cannot hold two authors' `pump`.
- A new notification channel or a new widget still means changing IRON.
- Someone who wants "install one thing" gets two steps when equipment needs
  both a package and a program.

## Revisit when

- Two independent authors cannot use a door for the same reason.
- A package needs a widget or a symbol that it cannot bring.
