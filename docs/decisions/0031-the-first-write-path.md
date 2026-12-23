---
status: proposed
type: decision
---

# ADR 0031 — The First Write Path: One Command Service, Refused Until Authentication Outside Simulation

## Context

The command path, the transport's command semantics, and the edge executor
were specified but not built. The first command is the greenhouse vent, a
float32 setpoint with `limits`, `max_step`, and a feedback tag. The specs
left open who may command while there is no authentication, what
`max_step` is measured from, when feedback counts as reached, whether a
Modbus write is re-sent, how a request is made idempotent, and how the
endpoint is served without a READ-path crate reaching the WRITE path. The
rules themselves are in [command-path.md](../specs/command-path.md),
[protocol-drivers.md](../specs/protocol-drivers.md#writes),
[api.md](../specs/api.md#commands), and
[security.md](../specs/security.md#before-authentication-retired).

## Decision

1. The Command Service is its own crate, `iron-command`; the edge executor
   is `iron-edge`'s `executor` module, the only holder of write handles;
   the shared rules are pure, in `iron-domain::command`. All read one typed
   command from `iron-config`.
2. Outside `--sim` and `iron dev`, commands are refused and no executor or
   write handle exists, until authentication lands. Lifted by
   [ADR 0035](0035-authentication-for-a-farm-site.md): commands are now
   served to a logged-in user whose role permits them.
3. The runtime merges the Command Service's router under the API's guard;
   only `crates/iron-runtime/src/commands.rs` names a command handle.
4. A client-made `request_id` is required, kept in the journal.
5. The journal is a record-profile SQLite store whose triggers refuse every
   change; open commands are closed as unknown at start.
6. `max_step` needs `feedback_tag` and a GOOD feedback value.
7. Feedback tolerance defaults to 1 % of the limits span.
8. A Modbus write is sent once, never re-sent. Every answer that does not
   prove the write was refused — timeout, closed connection, exceptions
   `0x04`, `0x05`, `0x0B`, a failed read-back — is "may have happened".
9. A `?bit=` target, and a feedback tag with scaling or another unit, are
   rejected by `iron validate`: nothing is converted implicitly.
10. Under simulation the feedback tag follows the write, so the loop is
    visible in development.
11. The dashboard polls the command endpoint; the WebSocket stays read-only.
12. A correction raises a system alarm through the notifier's mechanism; the
    Command Service only calls a notice.
13. A second final state from the edge is refused by the binding
    (`REQ-TRN-017`) and logged by the edge, not journaled.

## Alternatives

- Serve commands on loopback without `--sim`: an unauthenticated write path to a plant.
- An optional idempotency key: a double-click writes twice.
- Re-send a write on timeout: a pulse or a counter can execute twice.
- `max_step` from the last written value: not relative to the process.
- Read-modify-write for one bit: the device can change the other bits in between.
- Live command state over the WebSocket: it would no longer be read-only.

## Trade-offs

- A real site cannot be commanded from IRON until authentication exists.
- More outcomes are "unknown", so the operator checks the process more often.
- Commands are refused exactly when the feedback value is unknown.
- `iron dev` restarts the Command Service on every apply; a command in
  flight then is journaled as unknown.

## Revisit when

- Authentication lands: lift the `--sim` gate (decision 2).
- A device class needs one bit of a register written: consider FC22.
- A site needs a tolerance other than the default often: reconsider 7.
- Edge and server run as separate processes: re-check the executor's
  in-memory duplicate-id memory across edge restarts.
