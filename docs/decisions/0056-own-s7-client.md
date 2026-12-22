---
status: proposed
type: decision
---

# ADR 0056 — Our own S7 client, reading many addresses per request

## Context

[ADR 0050](0050-industrial-protocols-and-the-driver-seam.md) decided to write
the S7 client ourselves, with `rust7` as a reference. Its source (0.1.2,
MIT, read on 2026-12-22) confirms that: blocking `std::net` sockets, one area
per request, a fragmented ISO telegram treated as an error,
and answers not matched to requests, so a late answer after a timeout is
taken for the next one. Snap7 stays what it was: an LGPL test tool that runs
as a separate process.

## Decision

- **Reused from `rust7`: knowledge, no code.** The telegram layouts and the
  meaning of codes `0x05` and `0x0A` were checked against it.
- **Reads are bytes, writes are elements.** A read asks for byte ranges, so
  neighbours of any type share a block. A write names one element of the
  target's own width, and a bit as a bit: the CPU does the masking, which
  is why a command may write one bit here and not in a Modbus register.
- **No tuning fields.** The block limit is the negotiated PDU, and a hole
  inside a data block is always readable, so there is no `max_block` or
  `max_gap` to set.
- **`cpu` names the family** instead of asking for a slot number; it only
  gives the default slot.
- **IRON connects as an operator panel** (connection type 2), which leaves the
  CPU's programming-device connection to the engineer.
- **Codes become words.** A refused write carries `refused_<status>`
  because S7 code `0x05` is "address out of range", while Modbus exception
  `0x05` may mean the write happened.
- Scan timing (`schedule`) and the TCP connector (`tcp`) moved out of the
  Modbus module, since a second polled driver needs them unchanged.

## Alternatives

- *Wrap `rust7` in a blocking thread.* One request per tag, and its answers
  are not matched to requests.
- *Bind Snap7.* C++ under LGPL inside a static binary.
- *A read-modify-write of the byte for a bit.* The PLC program can change
  its neighbours in between.
- *S7comm-plus, for optimized blocks.* Undocumented and signed; OPC UA is
  the open way to an S7-1500's symbols.

## Trade-offs

- Offsets move when a data block is edited; IRON cannot notice, because the
  protocol carries no names.
- Verified against a Snap7 server and our own in-process one, never a CPU.
  Whether a given firmware reports a closed PUT/GET as `0x8104` or as an item
  code is known only from public reports; both have the hint.

## Revisit when

- A real PLC has been tried and disagrees.
- A site needs LREAL, strings, or timers.
