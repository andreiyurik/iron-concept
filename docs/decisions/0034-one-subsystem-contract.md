---
status: proposed
type: decision
---

# ADR 0034 — One subsystem contract, and a site that stops whole

## Context

`iron server` runs seven parts in one process: historian maintenance, the
schedule, intake, the edge, the Command Service, the notifier, and HTTP.
Each had its own way to stop — a shutdown channel, a stop flag with a
deadline, abort on drop, a quit flag with a timeout — and the process
watched only three of them. If HTTP, the edge, or the Command Service
died, the process stayed up, partly working, and an unattended farm
would not notice. The stop order was held only by line order.

## Decision

- One contract in `iron-runtime` (`subsystem.rs`): a subsystem is a
  task with a name and a stop bound. It is given one `Stop`; when asked,
  it stops in its own way and returns. The site keeps the subsystems in
  a list in registration order, which is the one place the stop order
  is declared: it is the reverse.
- The site waits for either a stop request or the first subsystem to
  end. A subsystem that ends unasked — returning, failing, or
  panicking — stops the others and fails the site with its name
  ([deployment.md](../specs/deployment.md#the-single-process-role)). The
  whole site stops, so systemd restarts it from a known state.
- Panics unwind; the release profile does not set `panic = "abort"`. A
  panic ends the task it happened in and reaches the site as that
  task's `JoinError`, so it is reported like any other unasked end: one
  `error` line naming the subsystem, the stop order kept. Unwinding
  also keeps the notifier's contained failure (`REQ-NTF-029`) and the
  driver's restart after a panic (`REQ-DRV-007`) working, and `iron dev` reload is unaffected: a reload is a requested
  stop.
- The site exposes one `alive` signal — every subsystem runs and no
  stop has begun — for the systemd watchdog to report later.

## Alternatives

- **`panic = "abort"`** — simplest guarantee that nothing runs half
  alive, but skips the ordered stop (the edge buffer and intake are not
  committed), breaks `REQ-NTF-029` and `REQ-DRV-007`, and behaves
  differently from the test build.
- **Restart a failed subsystem in place** — keeps the rest up, but each
  subsystem's restart would need its own state rules; systemd already
  restarts the process, and a restart of the whole site is the one path
  that is tested.
- **A `Subsystem` trait with one implementation per part** — more types
  for the same behaviour; a spawned task plus a stop signal fits every
  part, the notifier's thread included.

## Trade-offs

- One failing part takes the whole site down for a restart, including
  the parts that worked; the edge buffer covers the gap while it
  restarts (`REQ-EDG-021`).
- Stopping is sequential, so slow stops add up; the sum of the bounds
  ([deployment.md](../specs/deployment.md#the-single-process-role)) must
  stay under systemd's default stop timeout of 90 s.
- The Command Service stops after the edge and runs until asked, not
  until HTTP drops its submission handle, so a result the edge reports
  while it stops still reaches the service that journals it.
- A cut-off subsystem's tasks are ended, not the work they handed to a
  thread; joining every blocking store write would need machinery in
  each store for a case the busy timeout already covers.

## Revisit when

- A part fails often enough that a restart of the whole site costs
  more than restarting it alone.
- The systemd watchdog is built: it reports the `alive` signal and may
  need a liveness heartbeat from inside the subsystems, not only their
  being alive.
