---
status: proposed
type: decision
---

# ADR 0050 — Industrial protocols: whose code, and one seam for all of them

## Context

IRON spoke Modbus TCP only. The owner decided on 2026-12-22 to add the other
common protocols, using open implementations where one fits and our own code
where none does. Several drivers are built in parallel, and Modbus was
assumed in the validator, the plan, the agent, the executor, and the log.

Constraints: `unsafe` stays forbidden in our crates, one static binary with
no C library is strongly preferred, tokio is the runtime, and nothing under
GPL, LGPL, or a non-commercial licence is linked.

## Decision

### Whose code

Checked on 2026-12-22 against crates.io, GitHub, the RustSec database, and
the published sources (size and `unsafe` are counts over `src/`).

| Protocol | Candidate | Facts | Verdict |
|---|---|---|---|
| OPC UA | `async-opcua-client` 0.20.1 (2026-12-21) | MPL-2.0, pure Rust on tokio, no `unsafe` in client, core, or types; subscribe, read, write, browse, certificates; one lead maintainer and several contributors; uses `rsa` 0.10, which has the fix for RUSTSEC-2023-0071 | **Adopt**, with a per-crate MPL-2.0 exception |
| | `open62541` 0.12.1 | MPL-2.0, wraps the C library | Rejected: C dependency |
| | `opcua` 0.12.0 | Last release 2024-01 | Rejected: succeeded by `async-opcua` |
| MQTT 3.1.1 and 5 | `rumqttc` 0.25.1 (2025-11-21) | Apache-2.0, no `unsafe`, tokio, optional rustls; repository quiet since 2026-05 | **Adopt** its packet codec only, for 3.1.1 ([ADR 0057](0057-mqtt-client.md)); `rumqttc-next` 0.35.0, an active fork, is the fallback |
| Sparkplug B | `srad` 0.7.0 | MIT or Apache-2.0, small user base | **Later**, on top of MQTT |
| Siemens S7 | `rust7` 0.1.2 (2025-08-15) | MIT, no dependencies, 986 lines, blocking sockets, one area per request | **Write our own** on tokio with multi-variable reads; `rust7` is a reference |
| | Snap7 bindings | The library is C++ under LGPL | Rejected |
| Modbus RTU, RTU over TCP | our own frames + `serial2-tokio` 0.1.28 | BSD-2-Clause or Apache-2.0, no C library | **Write our own** framing under the existing polling |
| | `tokio-serial` 5.5.0 | Stands on `serialport`, MPL-2.0 | Rejected: a second licence exception for nothing |
| EtherNet/IP (Logix) | `rust-ethernet-ip` 1.2.1 (2026-08-23) | MIT, active, one maintainer, 87 `unsafe` sites, installs a `tracing-subscriber` dependency | **Wrap** if it holds against an independent simulator, else write our own |
| | `rseip` 0.3.1 | Last release 2022-11 | Rejected: dormant |
| BACnet/IP | `bacnet-rs` 0.4.0 | MIT or Apache-2.0, no `unsafe`, young | **Later**: building automation, reachable through a gateway |
| IEC 60870-5-104 | `iec104` 0.6.0 | MIT, no `unsafe`, young; `lib60870` is GPL-3.0 | **Later**: grid and large water utilities |
| DNP3 | `dnp3` 1.8.0 | Licence allows non-commercial use only | **Later**, and not with this crate |

RustSec lists nothing against these candidates. Not verified: that any of
them works against real hardware, and the transitive advisories of the ones
not yet in `Cargo.lock`; each driver checks its own.

### The seam

- **Address grammar and connection fields live in `iron-config`**, one
  module per protocol under `protocol/`, registered in one macro line that
  also produces the `Address` and `Settings` enums. The validator, the
  manifest, and the edge handle these enums and name no protocol. A module
  that lacks a part does not compile.
- **`iron-drivers` depends on `iron-config`** and opens a declared
  connection into a `Driver`: it starts reading, and separately gives out
  the write handle, which only the command executor asks for. The WRITE-path
  boundary is unchanged: `iron-config` reaches no driver.
- **Supervision, backoff, and the write queue are shared**; a protocol
  supplies one session. A subscribed protocol also uses `Held`, which turns
  pushes into the same regular outcomes polling gives
  and the supervisor marks its points unreachable whenever a session ends
  (`REQ-DRV-012`, `REQ-DRV-040`, `REQ-DRV-042`).
- **The protocol of a connection follows from the addresses that use it**
  (`REQ-DRV-041`).

- **What a connection has in common is its timeout and retries.** Host,
  port, or a serial port are the protocol's own settings, and its field
  specs stand in its module; the schema of `connections.yaml` is their
  union. An address always begins with the connection's name.

What the seam does not solve, left to the Modbus RTU driver: frames are
MBAP only, and one connection has one `unit`, so several devices on one
RS-485 port need that driver to share the port between them.

## Alternatives

- *A `protocol:` field on a connection.* States a second time what every
  address already says, and can contradict it.
- *Trait objects for addresses.* Downcasts in every driver, and equality and
  cloning by hand; the compiler no longer lists what a protocol must have.
- *Grammar in the driver crate, injected into the validator.* A validator
  whose verdict depends on who calls it.
- *One crate per protocol.* Manifests and graph rules for no gain while all
  drivers ship in one binary.

## Trade-offs

- A protocol is two modules, not one, because configuration may not depend
  on drivers.
- `iron probe` stays Modbus-only; another protocol brings its own way to
  look at a device.
- Adopted crates bring large dependency trees into the edge.

## Revisit when

- An adopted crate goes a year without a release, or gets an advisory it
  does not fix.
- A site needs BACnet/IP, IEC 104, DNP3, or Sparkplug B.
- A vendor protocol cannot be linked for licence reasons: it becomes a
  plugin ([ADR 0008](0008-extensions-beyond-elixir.md)).
