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
- **An answer is used only when it can be proven to be the answer.** The bus
  keeps the unanswered requests of each unit. The one assumption is that a
  unit answers in the order it was asked. An answer is attributed to the
  oldest request it fits, and a request is sent only when no older one could
  have the same answer. Otherwise a question with another shape goes first
  (one register fewer, or another read function); whatever answers it, even
  an exception, puts the older ones behind. No waiting time could prove this:
  a unit slower than its `timeout` stays one answer behind for ever. It costs
  one exchange per unit when the port opens and one after a miss.
- **There is always a question to ask.** After many lost answers every
  shape may have an older unanswered request. IRON then asks the shape with
  the fewest and repeats: an answer goes to the oldest request it fits, so
  each one puts at least one older request behind, and a unit that is well
  again is in step after a few exchanges. Waiting for the ledger to forget
  would leave it bad for minutes.
- **An echo is learnt, not configured.** A read whose copy cannot pass for its
  answer shows whether the adapter echoes. A request whose copy can (function
  5 and 6, a few coil reads) waits until that is known, and then an echo is
  removed before an answer is accepted. Noise as long as half a request may
  be a damaged echo, so on a line with noise before every answer it is never
  known: values are read, every command is refused as `line_noisy`, and the
  log says so. A bad line is repaired; it is not a line to command over.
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
  one more `timeout` and one question if this unit has just missed an answer;
  up to one `timeout` for a noisy line to fall silent; and up to two, under
  the same lock, if the port must be reopened. A `ttl` below the sum can expire because of
  another unit alone.

## Alternatives

- *A bus entry with a list of units.* A new level in the file and in every
  address, for three lines saved per device.
- *An actor task that owns the port.* The same queue with messages, a
  lifetime of its own, and cancellation to build.
- *`tokio-modbus` for RTU.* It would replace the tested polling and write
  path to gain a CRC and a frame length.

## Trade-offs

- A unit that answers out of order would break the proof; a serial device has
  one request at a time. An unanswered request is forgotten after 5 minutes.
- A second master on the line, or another client of the same gateway, is not
  supported.
- Opening a port costs one `timeout` before the first value.
- Two paths to one adapter (`/dev/ttyUSB0` and its `by-id` name) are found
  when the port opens, not by `iron validate`.
- Tried on pseudo-terminals and against diagslave, never on a real RS-485
  bus: transceiver turnaround, echo, and termination are untested.

## Revisit when

- A real bus has been tried and disagrees.
- An adapter needs the kernel's RS-485 mode switched on by IRON.
