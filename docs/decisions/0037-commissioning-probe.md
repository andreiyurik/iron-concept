---
status: proposed
type: decision
---

# ADR 0037 — A read-only probe beside the driver, reached by the registry through an injected function

## Context

Commissioning a small site starts with an unknown Modbus device: which
addresses answer, and in which byte order a 32-bit value is sent
([field-verification.md](../specs/field-verification.md#before-the-checklist-iron-probe)).
The probe must be safe against a live device, and reachable from the CLI
and the MCP server through the one operations registry in `iron-core`.
But `iron-drivers` is a WRITE-path crate, and `iron-core` may reach none
([crate graph](../../scripts/crate-graph.py), [ADR 0029](0029-config-model-crate.md)).

## Decision

- **The logic is pure, in `iron-domain::probe`:** ranges and caps, the
  scan as a state machine (`Scanner::next_request` / `answer`) that
  blocks, halves on exceptions, and stops at the request cap or the first
  failure, and the decoding and ranking of candidates. The caps are
  constants, not options.
- **The I/O is `iron-drivers::probe`,** over the existing
  `modbus::client::Client` with no retries, so every request the device
  sees is one the scanner counted. It calls only `Client::read`, whose
  frame builder encodes function codes 1–4 and nothing else.
- **The registry reaches it by injection.** `probe` is declared in
  `iron-core::ops` like every other operation; `ops::Context` and
  `mcp::Server` carry an optional `Device` — a plain
  `fn(&Target, Job) -> Scan`. `iron-cli` passes
  `iron_runtime::probe::probe`; without one the operation answers that
  the build has no device access. `iron-core` keeps no driver dependency,
  and its tests probe a function that answers from memory.
- **`--write` corrects an existing tag only.** It edits `source` through
  `edit::apply`; a new tag is the printed snippet or an IO-list import, so
  the probe does not grow a second tag generator.

## Alternatives

- **A Modbus client inside `iron-core`** — a second client, and a
  network-capable shared crate. Rejected.
- **CLI-only probe in `iron-runtime`** — an agent could not see what a
  person sees; breaks the registry parity rule.
- **A trait object in the context** — the same seam with a lifetime and a
  `Debug` impl to carry; one function pointer is enough.

## Trade-offs

- An MCP client can read a live device. It is bounded by the same caps
  and function codes as a person's probe, flagged by `openWorldHint`, but
  it is still traffic on a plant network.
- The fourth MCP tool fired the deferred parity trigger; the `REQ-AGT-011`
  test covers every tool.
- The checklist, session, and report of the same spec stay pending; they
  add a session store and endpoints, not a second device path.

## Revisit when

- A second protocol needs probing: the `Device` signature grows a
  protocol, or each driver gets its own probe.
- Authentication lands: whether an agent may probe becomes a role.
