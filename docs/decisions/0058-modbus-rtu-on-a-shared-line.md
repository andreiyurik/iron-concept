---
status: proposed
type: decision
---

# ADR 0058 — Modbus RTU: one line shared by connections, framing apart from the protocol

## Context

[ADR 0050](0050-industrial-protocols-and-the-driver-seam.md) left two gaps
for this driver: frames were MBAP only, and one connection has one `unit`,
while an RS-485 port carries many. An RTU frame has no transaction id, so a
late answer looks like an answer to the next request.

## Decision

- **One connection per device, the port shared underneath.** Each unit keeps
  its own alias, `online` tag, timeout, retries, and backoff; the driver finds
  the connections that name one port and gives them one bus. The line's
  settings are repeated on each connection and must agree (`IRON-E131`).
- **The address stays `modbus://`.** How a device is wired is the
  connection's fact: moving it from RS-485 to Ethernet changes one entry,
  not every tag. The reserved scheme `modbus+rtu://` is retired.
- **Three layers:** `pdu` (requests, answers, grouping, writes; unchanged),
  a `Line` that carries one PDU and brings one back (`Mbap`, or a unit on a
  `Bus`), and the port. Modbus TCP keeps its behaviour and its vectors.
- **The bus is two fair locks, not a scheduler.** Polls queue on the first
  and commands skip it, so a dead unit costs the others one attempt at a time.
  A poll keeps its place while its own unit's commands go first, so no
  stream of commands can push it back.
- **Late answers are kept out by unit id, then by time.** A foreign unit id
  never matches. For the same unit nothing but time can tell, so a unit that
  missed its timeout is not asked again for one more `timeout`, and a port
  just opened is listened to for one `timeout`.
- **Libraries as decided there:** `serial2-tokio` 0.1.28 over `serial2`
  0.2.41 (both BSD-2-Clause or Apache-2.0). Their source was read: pure Rust
  over `libc`, settings read back after they are set. Used unmodified.
- **The port is held with an advisory lock** (`flock`), so a probe and a
  running server cannot read each other's answers.
- **How long a write may wait is bounded twice.** The hard bound is the
  command's `ttl`: the wait for the line ends with it, and the command is
  `EXPIRED`, unsent. Within it, polls of any number of units hold a write
  back for at most two exchanges, the one on the wire and the one next in
  line, each at most the longest `timeout` on the line plus the characters
  and the silence: by calculation 1.2 s at worst with `timeout: 300ms`, 9600
  baud, and full 125-register blocks. Added to that are commands sent earlier
  to this or other units, and one poll after every two of this unit's; up to
  one more `timeout` if this unit has just missed an answer; and up to two if
  the port must be reopened. A `ttl` below the sum can expire because of
  another unit alone.

## Alternatives

- *A bus entry with a list of units.* A new level in the file and in every
  address, for three lines saved per device.
- *An actor task that owns the port.* The same queue with messages, a
  lifetime of its own, and cancellation to build.
- *`tokio-modbus` for RTU.* It would replace the tested polling and write
  path to gain a CRC and a frame length.

## Trade-offs

- An answer more than twice the `timeout` late to the same unit can still be
  taken for another of the same shape. The cure is a longer `timeout`.
- Opening a port costs one `timeout` before the first value.
- Two paths to one adapter (`/dev/ttyUSB0` and its `by-id` name) are found
  when the port opens, not by `iron validate`.
- Tried on pseudo-terminals and against diagslave, never on a real RS-485
  bus: transceiver turnaround, echo, and termination are untested.

## Revisit when

- A real bus has been tried and disagrees.
- An adapter needs the kernel's RS-485 mode switched on by IRON.
