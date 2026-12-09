---
status: proposed
type: decision
---

# ADR 0032 — The process log: the `log` facade, an own stderr logger, one line per change of state

## Context

A site runs for years on a small box — a Raspberry Pi or a mini-PC —
under systemd. Until now the drivers, the edge, the stores, and the
server wrote nothing: an integrator whose PLC was unreachable, whose
buffer store was quarantined, or whose historian maintenance kept
failing had to know which system tag to look at. Only the CLI's own
narration on stdout and the notifier's `eprintln!` lines existed.

Three different questions get asked of a running site, and each has one
place to be answered:

| Question | Who asks | Where |
|---|---|---|
| Is the plant's equipment and IRON itself healthy *now*, and what was it yesterday? | operators, alarms | system tags `_iron.*` — on the dashboard and in history ([protocol-drivers.md](../specs/protocol-drivers.md), [edge-agent.md](../specs/edge-agent.md)) |
| What went wrong, when, and why? | the integrator, in `journalctl -u iron` | the **process log** — this ADR |
| Who did what? | auditors, the shift lead | the journals: alarm acknowledge and shelve in the alarm journal ([ADR 0019](0019-alarm-journal-store.md)), commands in the command journal ([command-path.md](../specs/command-path.md)) |

The audit trail is never only in the log: a log rotates, is filtered by
level, and is not append-only. The log may mention an action; the
journal is the record.

`REQ-OPS-001` had asked for JSON objects on stdout. Stdout is already
taken — it is the CLI's narration (`✅ … serving …`) and, for `iron
agent mcp`, the MCP protocol — and journald already stores a timestamp,
the unit, the PID, and a priority for every line, so a JSON envelope
would repeat all of it in every line on a box with an SD card.

## Decision

**Crate.** Library code logs through the `log` 0.4 facade, which is
already in the dependency tree (it comes with `ureq`, and `iron-notify`
uses it to protect the bot token, [ADR 0023](0023-notification-delivery.md)).
The logger is ours, about 150 lines in `iron-runtime::process_log`: no
`env_logger`, no `tracing`. No crate is added to `Cargo.lock`.
`iron-edge`, `iron-sqlite`, and `iron-runtime` gain a direct dependency
on `log`; `iron-drivers` does not — the edge turns the driver's events
and readings into log lines, so the drivers keep no logging of their own.
The pure rate limiting (`Throttle`, `Transitions`) and field quoting live
in `iron-domain::report`, because the edge and the runtime both need them
and they do no I/O.

**Destination and format.** stderr, one event per line:

```
<level> <subsystem>: <event> key=value key="value with spaces"
warn edge: connection down alias=gh_node_1 target=192.168.50.11:502 cause=unreachable
```

The subsystem is the crate that logged, without `iron_` (`edge`,
`runtime`, `sqlite`). No timestamp — journald, Docker, and the terminal
each add their own — and never an ANSI escape; control characters in a
message are replaced. When stderr *is* the journal — systemd sets
`JOURNAL_STREAM` to the device and inode of that stream, and the
logger compares them with `fstat` of fd 2 — every line starts with the
syslog priority, `<3>` error, `<4>` warn, `<6>` info, `<7>` debug, so
`journalctl -p warning` works. A multi-line message becomes several
lines, each with the prefix.

**No caller ever waits on the output.** A logging call formats its line
and hands it to a bounded queue (1024 lines) that one dedicated thread,
`iron-log`, writes to stderr. If journald or a pipe stops reading, the
queue fills and further lines are dropped and counted — the edge's event
loop and the async workers never block on a write — and once the writer
moves again it writes `process log output was blocked dropped=N`. An
explicit flush (a fatal error, a panic, a clean exit) waits for the
writer, up to one second.

**Levels.** `--log LEVEL` on `iron server` and `iron dev`, else
`IRON_LOG`, else the command's default: `info` for `iron server`, `warn`
for `iron dev`, whose stdout already narrates what `info` would say
(applied, rejected, serving). `RUST_LOG` is not read: its per-module
syntax is for the people who write the code, not the people who
commission a site, and one name in the `IRON_` family is easier to find.
An unknown level refuses to start, exit 2. IRON's own records use
`error`, `warn`, `info`, and `debug`; `trace` is accepted and prints the
same as `debug`.

**Only IRON's own records are printed.** The logger's `enabled` answers
false for any target that does not start with `iron_`, and it drops a
record whose module is not one of IRON's crates. A third-party library
can therefore never print — `ureq`'s `trace`, which carries the bot token
in the request path, cannot reach the output at any level, and `ureq`
even sees trace as disabled and masks the path. The notifier's cap of the
process-wide maximum level to `debug` (`REQ-NTF-020`) stays as a second
fence. Every line, including a panic's message, also has the configured
secrets — `IRON_TELEGRAM_TOKEN` and `IRON_PING_URL` as read from the
environment at start, when at least 8 characters long — replaced by
`<secret>`.

**Panics are never silent.** A panic is one `error` line with thread and
location. When the level is `off`, so `error` is not enabled, the same
redacted line is written straight to stderr instead of being dropped.

**What is logged** (the list the spec makes normative): start, with a
configuration summary; each store created or migrated; a quarantined or
unavailable edge buffer store; every connection's up and down; device
exceptions, undecodable values, and a unit id mismatch; each `iron dev`
reload; a shutdown request and the completed stop; a panic, as one
`error` line with thread and location; and for a subsystem that keeps
running while it fails — the notifier, buffer store writes, historian
maintenance, a restarted connection task — its first failure and its
recovery.

**Rate limiting.** Lines are written on a *change of state*, not per
attempt: a PLC that stays unreachable through a hundred reconnect
attempts is one line. A connection writes at most 3 lines per 60 s; a
change beyond that is held, and as soon as the 60 s pass one line gives
the current state and how many changes it covers (`changes=14`). A change
still held when the process shuts down is written as the edge stops, so
the last state is never lost. A repeated failure with the same key (the
same device exception on every poll) is one line per 60 s with the
number held back (`suppressed=599`).

**What is not logged:** a sample's value, a poll's result, a request or
response body, a secret, an alarm transition (the alarm journal holds
it), an operator's action as its only record.

## Alternatives

- **`tracing` + `tracing-subscriber`.** Spans and structured fields are
  the better tool for a distributed system, and plant mode may want them.
  For one process on a Pi they add two crates and their dependency trees,
  a second facade next to `log` (which `ureq` keeps using), and a bridge to
  configure correctly for the token guarantee. Rejected for now.
- **`env_logger`.** Small and familiar, but it brings `RUST_LOG`
  filter syntax, colors that must be turned off, a timestamp journald
  duplicates, and it prints third-party records unless filtered — the
  token guarantee would rest on a filter string. Rejected.
- **`eprintln!` through one function, no facade.** No dependency at all,
  but `ureq` logs through `log` regardless, so the guarantee about its
  records would still need a `log` logger; and library crates would need
  a handle passed down to every call site. Rejected.
- **JSON lines on stdout** (`REQ-OPS-001` as first written). Stdout
  belongs to the CLI and MCP; journald already carries the envelope.
  `key=value` fields stay grep- and LLM-readable. The requirement is
  retired and replaced by the process-log requirements in
  [deployment.md](../specs/deployment.md#the-process-log).
- **Logging every reconnect attempt.** It is what most drivers do, and
  it is the log flood this ADR exists to prevent: a site with ten
  unreachable PLCs would write tens of thousands of lines a day to an
  SD card.

## Trade-offs

- No timestamp in the line: output redirected to a plain file, outside
  journald or a container runtime, has none. `journalctl`, `docker logs`,
  and `ts` add one; the guide says so.
- Throttling hides detail: between the 3rd and the summary line of a
  flapping connection, the exact times of each change are not in the log.
  The `_iron.*.connections.*.online` system tag, stored in history, has them.
- `iron dev` and `iron server` both narrate on stdout and log on stderr:
  under systemd both reach the journal, and the start is told twice — once
  as the CLI's sentence, once as the log's `key=value` summary.
- Under a blocked output, lines are lost (and counted), never delayed:
  a log that stalls the plant's polling would be worse than a gap in it.
- The logger, the panic hook, and the level are process-wide: the second
  `install` in a process fails, so tests that need the real logger run in
  their own test binary.
- A driver's connect error is classified (`unreachable`, `no-answer`),
  not quoted: the driver does not keep the operating system's error
  (connection refused versus timed out). Adding it touches the driver's
  session loop and is left to a later change.

## Revisit when

- Plant mode splits the roles across processes and machines and a
  request needs to be followed across them — then spans (`tracing`) earn
  their weight.
- A site needs logs shipped off the box (syslog over the network, Loki):
  decide whether the shipper reads journald or IRON writes a second sink.
- Integrators ask for per-subsystem levels (`IRON_LOG=edge=debug`).
