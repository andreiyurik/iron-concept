---
status: proposed
type: decision
---

# ADR 0017 — The Edge Agent: a Pure Pipeline and Buffer in an Asynchronous Shell

## Context

`iron-edge` turns configured sources into transport messages
([specs/edge-agent.md](../specs/edge-agent.md)). It sits between the drivers
(`iron-drivers`), the transport contract (`iron-transport`), and the project
model (`iron-core`). Its behavior — pipeline order, quality, derived tags,
publish filter, store-and-forward overflow — must be testable without
sockets or wall-clock time, and the command executor must be addable later
as a separate component without the acquisition loop ever holding a write
capability ([specs/read-write-separation.md](../specs/read-write-separation.md)).

## Decision

1. **A library crate, `iron-edge`, in three layers.** `plan` turns the
   validated `iron-core` project and the edge's areas into driver
   configurations and tag specifications; `pipeline` and `buffer` are
   synchronous state machines with no I/O, pinned by
   [`conformance/edge.yaml`](../../conformance/edge.yaml); `agent` is the
   asynchronous shell that runs drivers, the transport session, heartbeats,
   replay, and the once-per-second system tags. The binary wiring
   (`iron server --role all`, `iron dev`) comes later and only calls
   `iron_edge::start`.
2. **One driver event type.** Modbus and the simulator (`iron_drivers::sim`)
   both emit `iron_drivers::Event::Reading` with per-point outcomes, so the
   pipeline never knows which driver produced a value.
3. **Drivers stamp with a monotonic instant; the agent converts.** A
   reading carries a `tokio::time::Instant`. The agent maps it to UTC
   milliseconds through the injected `Clock`
   (`now_ms − (Instant::now() − at)`). Drivers need no clock trait, and
   tests run on paused tokio time with a clock derived from it.
4. **The command side is handed off, never held.** On every session the
   agent passes `EdgeCommands` to an optional channel for the future
   executor and drops its own reference; with no executor the transport
   reports the command side closed (`executor_offline`).
5. **The store-and-forward buffer is in memory for now.**
   `REQ-EDG-021` (the buffer survives a restart) is not met by this
   implementation. The buffer's interface (push, next waiting, sent, ack,
   session ended) is what a persistent store has to implement.
6. **A test-only crate, `iron-testkit`** (`publish = false`), holds the
   in-process Modbus TCP device that both `iron-drivers` and `iron-edge`
   test against. It is never a runtime dependency.

## Alternatives

- **Pipeline in `iron-domain`.** It is pure, but edge-specific; the domain
  crate holds logic shared by edge, server, and validator.
- **A `Clock` in `iron-drivers`.** It would need the trait to move out of
  `iron-transport` or a driver→transport dependency, for a value the
  monotonic instant already provides.
- **SQLite now.** A C dependency and a schema before the server side that
  consumes the replay exists; deferred to the change that adds it, with the
  requirement already numbered so the gap is visible.
- **Including the driver tests' helper by path** from another crate's
  tests: zero new crates, but a fragile cross-crate `#[path]`.

## Trade-offs

- Until `REQ-EDG-021` is met, an edge restart loses whatever was not yet
  acknowledged — exactly the case the buffer exists for.
- Acquisition timestamps come from the wall clock, which can step. A step
  back would make every later result older than the tag's last published
  sample; withholding such results would hide quality changes, BAD
  included, until wall time caught up, and freeze the system tags with
  them. So a change is never held back: it is stamped one millisecond after
  the last published sample and marked `clock_suspect` (`REQ-EDG-018`), and
  the agent marks every sample suspect from the moment the clock reads
  earlier than its high-water mark until it passes that mark again
  (`REQ-EDG-025`). What remains is that timestamps in that window are only
  ordered, not accurate; heartbeats pause until the clock passes the last
  published time.
- A message the transport refuses as outside the edge's areas is a
  configuration fault. It is dropped and counted in
  `_iron.<edge id>.link.refused` rather than treated as a loss, so a
  mismatch between the edge's areas and the deployment cannot turn into an
  endless retry (`REQ-EDG-028`).
- One more crate in the workspace, even if test-only.

## Revisit when

- The persistent buffer is built (`REQ-EDG-021`): record whether SQLite or
  an append-only file, and why.
- A subscribed driver (OPC-UA) needs device timestamps next to agent ones.
