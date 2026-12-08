---
status: proposed
type: decision
---

# ADR 0016 — An Own Minimal Modbus TCP Client, Not tokio-modbus

## Context

The first real driver is Modbus TCP polling
([specs/protocol-drivers.md](../specs/protocol-drivers.md)). It needs read
requests for the four tables (function codes 1–4), the MBAP header,
transaction identifiers, exception responses, and the protocol limits of
125 registers and 2000 bits per request (Modbus Application Protocol
Specification V1.1b3; Modbus Messaging on TCP/IP Implementation Guide
V1.0b). Writes belong to the command executor and come later
([specs/read-write-separation.md](../specs/read-write-separation.md)).

Around the wire format, the spec asks for behavior a library either gives
us or gets in the way of: a timeout on every request, a closed and reopened
connection with backoff, a late answer to a timed-out request never
mistaken for the answer to the next one, and a response that does not match
its request treated as a failed read, never as data (`REQ-DRV-018`).

The obvious candidate is `tokio-modbus`. It was evaluated at its latest
version, 0.17.0 (2025-10-22), by reading its source:

- **Licence and maintenance.** MIT OR Apache-2.0, compatible with IRON's
  Apache-2.0 ([0005](0005-apache-2-license.md)). Maintained by slowtec GmbH
  with regular releases since 2017; 0.16.4 and 0.16.5 were yanked for a
  behavior change in 2025.
- **Exceptions.** Returned as a typed `ExceptionCode` in a nested
  `Result`. Adequate.
- **Transaction ids.** The TCP client (`service/tcp.rs`) numbers requests
  and compares the response header with the request; on a mismatch it
  returns `ProtocolError::HeaderMismatch`. It does not discard a stale
  response and keep waiting, so after a timeout the late answer makes the
  *next* request fail as well.
- **Response length.** The client checks that the number of registers
  returned equals the number requested only with `debug_assert_eq!`
  (`client/mod.rs`): a short response is a panic in a debug build and
  silently fewer values in a release build. Coil responses are truncated to
  the requested count without checking the byte count.
- **Timeouts and reconnect.** The async client has no timeout and no
  reconnect; the caller wraps both. A timeout that cancels a read
  mid-frame is safe only because its codec buffers, which is an internal
  detail.
- **Weight.** Beyond `tokio`, the TCP client brings `async-trait`,
  `byteorder`, `bytes`, `crc`, `futures-core`, `futures-util`, `log`,
  `thiserror`, and `tokio-util`. Most of its 6,100 lines are RTU framing,
  servers, writes, and function codes IRON's polling does not use.

## Decision

`iron-drivers` contains its own read-only Modbus TCP client: request
encoding for function codes 1–4, a buffered MBAP frame reader, and a reply
parser that checks function code, byte count, and value count against the
request. Responses are matched by transaction id; a response to an earlier
request is discarded. A response's unit id is not significant for a server
directly on TCP/IP (Implementation Guide V1.0b §4.4.1.3), so a mismatch is
reported once as a diagnostic and does not fail the read. No write function code is
implemented in this crate yet; the command executor adds them when the
WRITE path is built, behind its own handle.

The client is about 150 lines on top of `tokio` alone. It is tested against
an in-process test server and, in CI, against `diagslave`, an independent
implementation (FieldTalk diagslave from modbusdriver.com, used under its
free licence, which permits use without charge; CI downloads it and pins
the archive's SHA-256, so a changed download fails the job instead of
passing silently).

The driver library lives in a new crate, `iron-drivers`, not
`iron-modbus`: the driver contract, supervision, backoff, and connection
health are shared by every driver, and the simulator driver (`sim://`)
belongs there next. A protocol with heavy dependencies (OPC-UA) gets a
cargo feature or its own crate when it arrives.

## Alternatives

- **`tokio-modbus` 0.17.0** — rejected for the reasons above: the
  transaction-id and response-length behavior would need a wrapper that
  re-validates every reply, and the wrapper could not fix the stale-response
  case without reaching into its framing. It would be the right choice if
  IRON needed RTU, servers, or the long tail of function codes.
- **`tokio-modbus` with patches upstream** — worth offering, not worth
  waiting for: the read path IRON needs is smaller than the patch.
- **`rmodbus`** (framing only, no I/O) — not evaluated in depth; it leaves
  the same I/O, timeout, and matching code to us and adds a dependency for
  the part that is easiest to write.

## Trade-offs

- IRON owns protocol correctness for the read path. Mitigations: unit tests
  built from the specification's own examples, a test server written
  independently of the client, and the diagslave job in CI.
- Every later Modbus feature (writes for the command executor, Modbus RTU,
  `concurrency` above 1) is code we write. Writes are four function codes;
  RTU is a different framing and may be the point where a library pays
  for itself.
- The diagslave job depends on a third-party download. If the site changes
  the archive the job fails until the checksum is updated, which is
  deliberate. If the site disappears, the in-process server still covers
  the same cases and the job is replaced by another independent simulator.

## Revisit when

Modbus RTU or a Modbus server role is committed to the roadmap; or the own
client's defect rate in the field exceeds what a maintained library would
have; or `tokio-modbus` discards stale responses and validates response
lengths in release builds — then the trade is weight against ownership,
and ownership loses.
