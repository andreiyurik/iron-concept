---
status: proposed
type: decision
---

# ADR 0015 — Transport Messages in iron-domain, Bindings in iron-transport, Capabilities as Handles

## Context

The transport contract ([specs/transport.md](../specs/transport.md)) is what
`iron-edge` and `iron-server` will both be built on. Three choices had to be
made before either exists: where the message types live, what shape the
API has so that READ and WRITE stay separate
([specs/read-write-separation.md](../specs/read-write-separation.md)), and
whether that API is synchronous or asynchronous. The default deployment
runs both roles in one process over an in-process binding; plant mode will
add a NATS binding later. Both must satisfy the same contract, and
application code must not be written against either one (`REQ-TRN-001`).

## Decision

1. **Message types, identities, version negotiation, area ownership, and
   the clock-offset formula are pure, and live in `iron-domain`**
   (`iron_domain::transport`). They have no I/O, no dependencies, and are
   pinned by `conformance/transport.yaml`. The spec already said message
   types are defined once in `iron-domain`; this keeps it true.
2. **Bindings live in a new crate, `iron-transport`.** It owns the channels,
   the session table, and the clock. Its first and only binding today is
   in-process (`iron_transport::in_process`). The NATS binding stays
   spec-only until plant mode is built.
3. **Capabilities are handles.** Creating a bus returns four separate
   handles, each exactly once:
   - `DataReceiver` — the server's READ side: samples, alarm events, gap
     markers, each with an acknowledgement.
   - `CommandSender` — the Command Service's WRITE side: send a command,
     receive command results. It is not `Clone`; whoever is handed it at
     startup is the only sender of commands.
   - `EdgeConnector` — how an edge opens a session. A session splits into
     `EdgeData` (send data), `EdgeCommands` (receive commands, send
     results), and `Heartbeat`.
   - `Sessions` — a read-only view of which edges are live.
   No method on a READ handle returns a WRITE handle, so a component given
   only `DataReceiver` or `Sessions` cannot send a command. The handle
   types are the contract's; the binding is a private backing behind them,
   so a second binding adds a backend, not a second API.
4. **Asynchronous, executor-neutral.** The handles expose `async` receive
   and send plus non-blocking `try_` variants, built on `tokio::sync`
   channels with only the `sync` feature: no runtime, reactor, or thread is
   started by the crate. Time is read through a `Clock` trait, so session
   liveness and TTL checks are deterministic in tests.
5. **Commands are handed over, never held.** A command goes into the live
   session's small bounded inbox with a non-blocking send; if there is no
   live session, the inbox is full, the TTL has passed, or the config hash
   differs, the call returns at once with a reason. The inbox is dropped
   with its session, and an edge whose session has ended discards anything
   left in it. Every command handed over is **outstanding** for its edge
   until a final result: one the edge never received gets an `EXPIRED`
   result from the binding when the session ends, and only the edge it
   was handed to may report on it (`REQ-TRN-016`, `REQ-TRN-017`).
6. **The result channel is unbounded, and bounded by what feeds it.** A
   result reaches it only for a command the Command Service itself sent,
   once per `(id, state)` while the command is outstanding, plus at most
   one `EXPIRED` the binding produces for a command its edge never
   received. So the queue holds at most, per command sent and not yet read
   back, its accepted states plus one: an edge cannot add results without
   new commands, and a Command Service that stops reading also stops
   sending. The cap on outstanding commands bounds how many are in flight
   at once, not the queue. A bounded channel would force a choice between
   blocking the edge or dropping a final result; the second breaks
   "nothing is dropped silently", the first lets a slow Command Service
   stall command execution.
7. **The command side can close on its own.** Dropping `EdgeCommands`
   while the session otherwise lives (an executor task that died) refuses
   later commands as `executor_offline`, and the commands its inbox still
   held expire with that reason once the binding sees the session still
   live — at the next command, result read, heartbeat, or data send. If
   the whole session ends first, in whatever order its handles drop, they
   expire as `edge_offline`. `Sessions` reports a live session that does
   not accept commands.
8. **The longest command window is an input.** The bus takes
   `longest_command_window_ms` (longest TTL plus grace plus longest
   `feedback_timeout`, [command-path.md](../specs/command-path.md)) and
   refuses a negative one or a result retention shorter than it. The
   server derives it from `config/commands/` when it builds the bus; that
   wiring is a later task.

## Alternatives

- **Everything in `iron-domain`.** Rejected: channels and a session table
  are runtime machinery, and `iron-domain` has no runtime dependencies by
  rule.
- **Separate crates for the data path and the command path.** Would make
  the READ/WRITE split visible in the crate graph, but both paths share
  one session (a dead session must stop data and commands together), so
  the two crates would need a third shared one for the session table.
  Handles give the same guarantee with one crate; `REQ-RWS-001` keeps
  applying to the Command Service crate and the driver write API, which is
  where the dependency-graph check is meaningful.
- **A trait per binding (`trait Transport`) used generically by the edge
  and server.** Deferred until a second binding exists; with one binding a
  trait only guesses at the shape the second one needs.
- **Synchronous API on `std::sync::mpsc`.** No dependency, but the server
  is built on tokio ([ADR 0009](0009-rust-for-the-server.md)) and every
  receive would need a blocking thread. `tokio::sync` is runtime-agnostic,
  so the cost is one dependency with no runtime attached.
- **Unbounded data channels.** Rejected: an unbounded replay lane turns a
  long outage into unbounded memory; bounded lanes push back on the edge,
  whose buffer is where waiting data belongs.

## Trade-offs

- The READ/WRITE split inside `iron-transport` is enforced by construction
  (who is handed which handle at startup), not by the crate graph. A
  reviewer has to check the wiring in the binary.
- Every data send takes no lock, but session liveness is checked on each
  send and each command, and a dying session takes the session-table lock
  once. Contention is untested; any throughput figure is a **target** until
  the scaling benchmark runs.
- `tokio` becomes a dependency of a library crate before any server code
  exists.
- The in-process binding cannot show the guarantees that exist only across
  processes: server catch-up from a stream, plugin subscribers, broker
  credentials. The spec lists them as not claimed in-process.

## Revisit when

The NATS binding is built — then decide between an internal backend enum
and a public trait, from two real implementations. Or the crate graph
check for `REQ-RWS-001` is written and it is cheaper to split the data and
command handles into separate crates than to review the wiring.
