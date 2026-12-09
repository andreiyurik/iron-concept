---
status: proposed
type: decision
---

# ADR 0031 — The First Write Path: One Command Service, Refused Until Authentication Outside Simulation

## Context

The command path ([command-path.md](../specs/command-path.md)) and the
transport's command semantics ([transport.md](../specs/transport.md)) are
specified, and the in-process binding implements them. Nothing has used
them yet: there is no Command Service, no edge command executor, and no
Modbus write. The first command to build is the greenhouse vent
(`examples/greenhouse/config/commands/vent.yaml`), a float32 setpoint with
limits, `max_step`, and a feedback tag.

Several questions are not settled by the specs: who may send a command
while there is no authentication, what `max_step` is measured from, when
feedback counts as reached, whether a Modbus write is re-sent on timeout,
how a request is made idempotent, and how the HTTP endpoint is served
without a READ-path crate reaching the WRITE path.

## Decision

1. **A distinct crate, `iron-command`**, holds the Command Service: request
   parsing, the checks against the command's definition, the journal, the
   lifecycle tracker, and its HTTP routes. A command is a typed model in
   `iron-config` (`Project.commands: BTreeMap<CommandPath, Command>`, with
   `Millis` and `TagPath` fields and every default a named constant
   recorded as defaulted), so the validator, the manifest
   ([ADR 0029](0029-config-model-crate.md)), the Command Service, and the
   edge executor read one definition; `runtime_agrees` checks that they do. Its name puts it on the WRITE
   path for `scripts/crate-graph.py`. The edge's command executor is a
   module of `iron-edge` (`executor.rs`), the only holder of the drivers'
   write handles. The pure rules — request checks, edge admission, the
   execution result, the lifecycle tracker, feedback matching, the grace
   window — live in `iron-domain::command`, so both sides share them.
2. **Refused outside simulation until authentication exists.** Under
   `iron server --sim` and `iron dev` the command endpoint is served and
   commands go to the simulator. Without `--sim` the endpoint answers 403
   `commands_disabled`, the executor is not started, and no Modbus write
   handle is created, so this build has no network write path to a device
   at all. The loopback-only listener, the Host and Origin checks, and the
   JSON-only POST rule of [api.md](../specs/api.md) apply to the command
   routes as to every other. Every request acts as identity `local` with
   role `operator`, as alarm actions do (`REQ-SEC-003`); a command that
   needs `engineer` or `admin` is refused.
3. **The HTTP composition.** `iron-command` builds its own router; the
   wiring crate merges it under the API's guard with
   `iron_server::api::router_with`, which takes an opaque router. The READ
   crate never names a command handle; only
   `crates/iron-runtime/src/commands.rs` does, and it is the one file on
   the crate-graph allowlist.
4. **Idempotency by a required `request_id`.** Each request carries a key
   of 1–64 letters, digits, `-` or `_`. The same key again returns the
   first command (200, `duplicate: true`) and sends nothing; the same key
   with another command or value is refused (409 `request_id_reused`).
   The key is a unique column of the journal, so it holds across restarts.
5. **The journal** is a SQLite file `commands.db` in the data directory,
   opened through `iron-sqlite` with the record profile
   ([ADR 0028](0028-one-way-to-open-a-store.md)): migration 1 creates the
   tables, migration 2 the triggers that abort every UPDATE and DELETE, so
   the store itself is append-only. A command row and its `ISSUED` event are committed in
   one transaction before the hand-over; if that fails the request is
   refused and nothing is sent. Requests refused by validation are
   journaled too, as `REJECTED` with the refusal code. At start every
   command without a final state is closed as `FAILED` / `outcome_unknown`
   ("the server stopped while the command was in flight"); nothing is
   re-sent.
6. **`max_step` needs `feedback_tag`** and is measured from the feedback
   tag's current value on the server, which must be `GOOD`; otherwise the
   request is refused (`feedback_unknown`). A step relative to anything
   else — the last value IRON wrote — would not be relative to the
   process. `iron validate` rejects `max_step` without `feedback_tag`.
7. **Feedback is reached** when the feedback tag is `GOOD` and within
   `feedback_tolerance` of the written value (equal, for bool). The
   optional `feedback_tolerance` defaults to 1 % of the `limits` span, and
   to exact equality without limits. `feedback_timeout` defaults to 10 s.
8. **A command write is sent once.** The Modbus driver sends a write
   request once, never again after a timeout, whatever `retries` says; a
   timeout or a closed connection is `outcome_unknown`. This is inside the
   "at most `1 + retries`" bound of `REQ-DRV-026` and removes the double
   execution that bound allows. The read-back is a read and may be retried.
9. **Function codes.** A coil is written with FC05, one register with
   FC06, two or four registers with one FC16, in the target's byte order
   (the connection's `order`, or the target's `?order=`). A target with
   `?bit=` is rejected by `iron validate`: writing one bit would need a
   read-modify-write the device can race. The read-back compares the raw
   registers, not a decoded number; a read-back that fails after an
   acknowledged write is `FAILED` / `readback_failed`, never an unverified
   `EXECUTED`.
10. **Simulation.** Under `--sim` a command's write goes to the simulator,
    which holds the value as the device would. When the command's feedback
    tag is simulated, it stops following its generator and moves to the
    written value: a numeric tag with `limits` ramps so the whole span
    takes half of `feedback_timeout`; a bool, or a numeric command without
    limits, steps after half of `feedback_timeout`, at most 1 s.
11. **Live state by polling.** The dashboard polls
    `GET /api/v1/commands`; the WebSocket stays read-only (`REQ-RWS-007`).
12. **A correction is visible and raises an alarm.** A result that
    arrives after an `outcome_unknown`, or contradicts an authoritative
    `EXPIRED`, is journaled as a correction, listed in the API's
    `attention` field and the dashboard, and raises the priority-1 system
    alarm `correction` on `_iron.server.commands.<command path>`, through
    the same system-alarm mechanism as the notifier's delivery alarm. The
    alarm is raised and returned at once, so it stands until acknowledged.
    The Command Service only calls a notice; the wiring crate turns it into
    the alarm, so `iron-command` never reaches the READ core.
13. **A second final state from the edge.** command-path.md said one is
    "journaled as ignored", while transport.md (`REQ-TRN-017`) has the
    binding refuse it back to the edge, so it never reaches the Command
    Service. The binding's rule stands — the result stays in the edge's
    log, nothing is dropped — and the journal records an ignored result
    only when one does reach it (after a restart, or through a binding
    without the check). The spec and its vector now say so.

## Trade-offs

- Refusing commands outside simulation means a real site cannot be
  controlled from IRON until authentication lands. That is the point: the
  alternative is an unauthenticated write path to a plant.
- A required `request_id` asks more of every client than an optional one,
  in exchange for a double-click or a retried HTTP request never writing
  twice.
- Never re-sending a write turns a lost answer on a flaky link into
  `outcome_unknown` more often than a retry would; the operator then
  checks the process. A double write of a setpoint is usually harmless,
  but a double pulse or a counter is not, and the driver does not know
  which it has.
- Refusing `max_step` without a GOOD feedback value blocks a command
  exactly when the process state is unknown — which is when a large step
  is least safe.
