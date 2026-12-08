---
status: draft
type: spec
depends-on: [tag-model, edge-agent, read-write-separation]
---

# Protocol Drivers

How the edge agent talks to field devices: connection parameters, protocol
addressing, how polls are grouped, and what happens when a device misbehaves.

> **v1 scope.** Modbus TCP only ([roadmap](../business/roadmap.md)). The
> driver contract, polling, and supervision rules below apply to every
> driver; addressing is specified for Modbus and the built-in simulator.
> Addressing sections for Modbus RTU, OPC-UA, and S7 are added when each
> driver is implemented, not ahead of it.

## The driver contract

A driver turns one *connection* and a set of *points* into samples. The
contract has two acquisition modes, because field protocols come in two
kinds and a contract shaped by the first would not fit the second:

| Mode | The driver | Protocols |
|---|---|---|
| **Polled** | Reads points when the agent asks | Modbus, S7, direct I/O |
| **Subscribed** | Registers points once; the device or broker pushes changes | OPC-UA, MQTT |

Everything after acquisition is identical for both: conversion, quality,
derived tags, deadband, alarms. For a subscribed point:

- `scan_rate` is the sampling interval requested from the device, not a
  polling period; the timestamp is the device's when the protocol provides
  one, with the agent's also kept ([edge-agent.md](edge-agent.md)).
- The driver MUST detect a dead subscription through the protocol's own
  keep-alive and report it; silence alone is not evidence that a value is
  unchanged. Quality then follows the same transitions as a failed poll. `REQ-DRV-012 integration`
- The polling rules below do not apply; the supervision rules do.

- A driver exposes two separate capabilities: a **read handle** used by the
  polling engine and a **write handle** used only by the command executor.
  The polling engine never holds a write handle
  ([read-write-separation.md](read-write-separation.md)).
- A driver returns raw values and a per-point outcome: a value, a protocol
  exception, a timeout (no valid answer), or unreachable (no connection). Conversion to engineering units, quality assignment,
  and deadband are `iron-domain` logic applied by the agent, not by the
  driver — so every driver gets identical semantics.
- The simulator is a driver (`sim://`) behind the same contract.

## Connections

A source URI names a host. The host is either an alias defined in
`config/connections.yaml` or a literal hostname or IP address.

```yaml
# config/connections.yaml — optional
plc-01:
  host: 192.168.10.20
  port: 502            # default 502
  unit: 1              # Modbus unit id, default 1
  order: ABCD          # byte order of 32- and 64-bit values, default ABCD
  timeout: 1s          # per request, default 1s
  retries: 1           # per request before the read counts as failed, default 1
  max_block: 125       # registers per read request, default 125
  max_gap: 0           # unrequested registers a block may read across, default 0
  concurrency: 1       # simultaneous requests on this connection, default 1
```

- `connections.yaml` is optional. A source with a literal host uses the
  defaults above. A project containing only `config/tags/` stays complete
  ([cli.md](cli.md), the complexity budget).
- An alias makes an address change a one-line diff and is the only place
  device-wide protocol parameters live.
- `iron validate` MUST reject an alias that is used but not defined when a
  `connections.yaml` exists and the name is not a syntactically valid
  hostname or IP address. `REQ-DRV-001 integration`

## Modbus addressing

```
modbus://<host>/<table>/<address>[?bit=<n>][&order=<order>]
```

| Part | Values |
|---|---|
| `table` | `coil` (read FC01, write FC05) · `discrete` (FC02) · `holding` (read FC03, write FC06/FC16) · `input` (FC04) |
| `address` | **Zero-based protocol address**, decimal or `0x` hex |
| `?bit=` | Bit 0–15 of a holding or input register, for `bool` tags packed into a status word |
| `?order=` | Per-tag override of the connection's byte order |

Normative rules:

- Addresses are zero-based protocol addresses — what goes on the wire.
  Datasheet notations such as `40001` or `4x0001` are **not** accepted in a
  source URI; `iron validate` MUST reject them with a hint giving the converted
  address. The check applies to decimal addresses that look like the
  notation (`4xxxx` on holding registers, `3xxxx` on input registers); an
  address written in hexadecimal is always taken literally, which is how a
  genuine protocol address in that range is expressed.
  `iron generate from-io-list` performs the conversion on import
  ([device-types.md](device-types.md)). `REQ-DRV-009 integration`
- The tag `type` decides how many registers are read: `int16`/`uint16` one,
  `int32`/`uint32`/`float32` two, `float64` four. A `bool` reads one coil or
  discrete input, or one bit of a register when `bit` is given.
- Decoding MUST follow `order`, which names the position of the value's bytes on the wire: `ABCD`
  (big-endian, the Modbus convention), `CDAB` (word-swapped), `BADC`
  (byte-swapped), `DCBA` (little-endian). For a 64-bit value
  the same four orders apply to its four words: `CDAB` reverses the word
  order, `BADC` swaps the bytes inside each word, `DCBA` does both. A wrong `order` is the most common cause of a
  plausible-looking wrong number; [field verification](field-verification.md)
  is what catches it. `REQ-DRV-010 integration`
- A multi-register value MUST be read in a single request. It is never
  assembled from two requests. `REQ-DRV-002 integration`
- A value wider than its connection's `max_block` cannot be read in one
  request, so the driver refuses to start that connection and names the
  points; it never splits them.

- The Modbus driver MUST match each response to its request by transaction
  identifier and discard a response to an earlier request, and MUST treat a
  matched response that carries another unit id or function code, or a
  number of values other than the number requested, as a failed read —
  never as data. `REQ-DRV-018 integration`

## Simulator addressing

The simulator is a polled driver whose points are signal generators instead
of device addresses. It is the only source in `iron dev`
([cli.md](cli.md#iron-dev)) and never opens a connection, so a `sim://`
source names no host and needs no entry in `connections.yaml`.

```
sim://<generator>
```

The same `<generator>` text, without `sim://`, is what
`iron dev --set <tag>=<generator>` accepts. This section is the one place
the generator grammar is defined.

| Generator | Value | Meaning, with `t` the time since the simulator started |
|---|---|---|
| `sine:<min>:<max>:<period>` | number | `(min + max)/2 + (max − min)/2 · sin(2π · t / period)`: starts at the midpoint, rising |
| `walk:<start>:<step>[:<min>:<max>]` | number | A random walk: `start` at the first sample, then each sample adds `step · (2u − 1)` with `u` uniform in `[0, 1)`, clamped to `[min, max]` when given |
| `step:<before>:<after>:<at>` | number or bool | `before` while `t < at`, `after` from `at` on |
| `cycle:<dwell>:<v1>:<v2>[:<v>…]` | number or bool | `v1`, `v2`, … in turn, each held for `dwell`, repeating |

- A number is written `[-]digits[.digits]` (`20`, `-4.5`) and lies within
  ±10¹⁵, so no generator arithmetic overflows; a bool is `true` or `false`.
  A duration (`period`, `at`, `dwell`) follows
  [tag-model.md](tag-model.md#durations).
- `iron validate` MUST reject a `sim://` source that does not match the
  grammar above or breaks one of its constraints: `min < max` for `sine` and
  for a bounded `walk`, `step > 0`, a bounded walk's `start` within
  `[min, max]`, `period` and `dwell` of at least `1ms`, at least two values
  in a `cycle`, and the values of one `step` or `cycle` all numbers or all
  bools. The diagnostic names the generator's grammar. `REQ-DRV-013 unit`
- `iron validate` MUST reject a generator whose value kind does not match
  the tag `type`: `sine` and `walk` on a `bool` tag, a bool `step` or `cycle`
  on a numeric tag, a numeric one on a `bool` tag. `REQ-DRV-014 unit`
- A generator's value MUST be a pure function of the generator text, `t`,
  the tag's `scan_rate`, and the tag path, so the same project produces the
  same values on every run and in every implementation. Time advances in
  samples: the value at `t` is the value of sample `k = floor(t / scan_rate)`,
  taken at `k · scan_rate`. A `walk` draws its `u` values from SplitMix64
  seeded with the 64-bit FNV-1a hash of the tag path's UTF-8 bytes; `u` is
  the generator's output shifted right by 11 bits, divided by 2⁵³. Sample
  values are pinned in [`conformance/sim.yaml`](../../conformance/sim.yaml). `REQ-DRV-015 unit`
- Before the hand-off, a generator's value MUST be held as the tag `type`
  holds it: for an integer `type` rounded to the nearest integer, halves
  away from zero, and saturated to the type's range; for `float32` rounded
  to the nearest `float32`; otherwise unchanged — what a register of that
  type would hold. `REQ-DRV-017 unit`
- The simulator MUST hand the agent each held value as a driver hands a raw
  value, with quality `GOOD`. Scaling, range quality, deadband, and alarms
  then apply unchanged ([tag-model.md](tag-model.md#scaling),
  [edge-agent.md](edge-agent.md)); with no `scaling` the generator's value
  is the engineering value. The hand-off is part of the `iron-edge`
  acquisition loop and is not implemented yet. `REQ-DRV-016 integration`

## Polling

For polled drivers.

- Points on the same connection, table, and scan rate form a **scan group**.
- Within a scan group the driver MUST coalesce adjacent addresses into
  blocks of at most `max_block` registers, reading across at most `max_gap`
  unrequested registers. The default `max_gap` is 0 because some devices
  answer an exception for undefined registers. `REQ-DRV-003 integration`
- For `coil` and `discrete` a block holds at most 2000 bits, the protocol's
  limit; `max_block` counts registers only. `max_gap` counts unrequested
  addresses in every table. Points that share registers (bits of one status
  word, a value and its low word) share a block.
- Block plans for given points and limits are pinned in
  [`conformance/polling.yaml`](../../conformance/polling.yaml).
- Every value decoded from one response MUST carry the same acquisition
  timestamp. `REQ-DRV-011 integration`
- A protocol exception for a block marks every point in that block `BAD`;
  the agent MUST then retry the affected points individually on the next
  scan so one bad address does not hide its neighbours, and report the
  offending address as a diagnostic. `REQ-DRV-004 integration`
- A point read individually after an exception stays individually read
  until the connection's configuration is reloaded; a diagnostic names the
  table, first address, and count of every request answered with an
  exception, so once a point is alone the diagnostic names its address.
- **Scan overrun.** If a scan group cannot complete within its scan rate,
  the agent MUST NOT queue scans. It skips to the next due time and counts
  the overrun. Overruns are visible, never silent. `REQ-DRV-005 integration`
- Due times are fixed multiples of the scan rate from the group's first
  scan. A scan that finishes after the next due time skips every due time
  before it finished and counts one overrun per skipped due time; a scan
  that finishes exactly on the next due time is on time.

## Supervision

Each connection runs as an independent supervised task.

- A slow, hung, or unreachable device MUST NOT delay polling of any other
  connection. `REQ-DRV-006 integration`
- Every request has a timeout. A connection that fails is closed and
  reopened with exponential backoff and jitter, capped at 30s by default.
  The first delay is 500ms and each failed attempt doubles it; the delay
  actually waited is drawn uniformly from its upper half, so connections
  that failed together do not retry together. The delay returns to 500ms
  once the connection has answered a request.
- A request not answered within `timeout` is sent again, up to `retries`
  times. A read still unanswered, answered invalidly, or cut off by a closed
  connection is a timeout for its points and for the points of the scan
  group not yet read in that scan, and fails the connection. A connection
  attempt that fails marks every point of the connection unreachable, once
  per outage. The `concurrency` parameter is not implemented yet: a
  connection has one request in flight.
- While a connection is down, its points follow the quality transitions in
  [edge-agent.md](edge-agent.md): stale → `UNCERTAIN`, then `BAD`.
- A panic inside a driver task MUST be contained to that connection: the
  task is restarted with the same backoff, and the agent keeps running. `REQ-DRV-007 integration`
- Writes share the connection but not the queue: a command write MUST NOT
  wait behind a full scan cycle. The command executor's request is sent
  ahead of pending reads. `REQ-DRV-008 integration`

### System tags

The agent publishes its own health as ordinary tags in the reserved `_iron`
area, so it is visible on dashboards and kept in history like plant data:

| Tag | Type | Meaning |
|---|---|---|
| `_iron.<edge id>.connections.<alias>.online` | bool | The connection is established and answering |
| `_iron.<edge id>.connections.<alias>.overruns` | uint32 | Scan overruns since agent start |

In v1 system tags are display and history only.

## Testing a driver

Core drivers run against a protocol simulator in `cargo test`; community
drivers run through `iron test --driver` ([extensions.md](extensions.md)).
Either way the conformance set includes: all four byte orders for every
multi-register type, block coalescing at the `max_block` boundary, an
exception inside a block, a timeout, a disconnect during a request, and a
scan overrun.
