---
status: proposed
type: decision
---

# ADR 0032 — The process log: the `log` facade, an own stderr logger, one line per change of state

## Context

A site runs for years on a small box under systemd. Until now the drivers,
the edge, the stores, and the server wrote nothing: an integrator whose PLC
was unreachable or whose buffer store was quarantined had to know which
system tag to look at. A running site is asked three questions, each with
one place to answer it: health now and yesterday (the `_iron.*` system
tags), what went wrong and why (the process log, this ADR), and who did
what (the alarm and command journals). A log rotates, is filtered, and is
not append-only, so it is never the audit record.

`REQ-OPS-001` had asked for JSON objects on stdout. Stdout is taken — the
CLI's narration and, for `iron agent mcp`, the protocol — and journald
already stores a timestamp, unit, PID, and priority for every line.

## Decision

The format, levels, events, rate limits, and exclusions are normative in
[deployment.md](../specs/deployment.md#the-process-log) (`REQ-DEP-013` to
`REQ-DEP-017`). This ADR decides how they are built.

1. **The `log` 0.4 facade and an own logger.** `log` is already in the
   tree (through `ureq`, and `iron-notify` uses it, [ADR 0023](0023-notification-delivery.md)).
   The logger is about 150 lines in `iron-runtime::process_log`; no crate
   is added to `Cargo.lock`. `iron-edge`, `iron-sqlite`, and
   `iron-runtime` depend on `log`; `iron-drivers` does not — the edge
   turns driver events into lines. The pure rate limiting (`Throttle`,
   `Transitions`) and field quoting live in `iron-domain::report`.
2. **stderr, `key=value`, no timestamp.** The journal's priority prefix is
   chosen by comparing `JOURNAL_STREAM` with `fstat` of fd 2; control
   characters in a message are replaced.
3. **No caller waits on the output.** A call formats its line into a
   bounded queue (1024 lines) drained by one thread, `iron-log`. When the
   reader stalls, lines are dropped and counted, and once it moves the
   writer says `process log output was blocked dropped=N`. An explicit
   flush (fatal error, panic, clean exit) waits up to one second.
4. **Levels: `--log`, then `IRON_LOG`.** `RUST_LOG` is not read: its
   per-module syntax is for developers, and one `IRON_` name is easier to
   find. IRON's records use `error` to `debug`; `trace` prints as `debug`.
5. **Only IRON's records.** `enabled` is false for any target not starting
   with `iron_`, and a record from another crate is dropped, so `ureq`'s
   `trace` (which carries the bot token) never reaches the output and
   `ureq` masks the path itself. The notifier's level cap (`REQ-NTF-020`)
   stays as a second fence. Every line, a panic's included, has
   `IRON_TELEGRAM_TOKEN` and `IRON_PING_URL` (read at start, when at least
   8 characters) replaced by `<secret>`.
6. **Panics are never silent.** One `error` line with thread and location;
   at level `off` the same redacted line goes straight to stderr.

## Alternatives

- **`tracing` + `tracing-subscriber`** — two crates, a second facade beside `log`, and a bridge to get the token guarantee right; spans can wait for plant mode.
- **`env_logger`** — `RUST_LOG` syntax, colors and timestamps to turn off, and third-party records printed unless a filter string says otherwise.
- **`eprintln!` behind one function** — `ureq` logs through `log` anyway, and every library call site would need a handle.
- **JSON lines on stdout** (`REQ-OPS-001` as first written) — stdout belongs to the CLI and MCP, journald carries the envelope; the requirement is retired.
- **A line per reconnect attempt** — ten unreachable PLCs would write tens of thousands of lines a day to an SD card.

## Trade-offs

- Output redirected to a plain file has no timestamp; `journalctl`,
  `docker logs`, and `ts` add one, and the guide says so.
- Throttling hides the exact times of a flapping connection's changes; the
  `_iron.*.connections.*.online` tag in history has them.
- Under systemd `iron dev` and `iron server` tell their start twice: the
  CLI's sentence on stdout and the log's summary on stderr.
- Under a blocked output lines are lost and counted, never delayed.
- The logger, panic hook, and level are process-wide, so tests needing the
  real logger run in their own test binary.
- A connect error is classified (`unreachable`, `no-answer`), not quoted:
  the driver does not keep the OS error, and keeping it touches its
  session loop — left for later.

## Revisit when

- Plant mode splits the roles across machines and a request must be
  followed across them: spans (`tracing`) earn their weight.
- A site needs logs shipped off the box: decide whether the shipper reads
  journald or IRON writes a second sink.
- Integrators ask for per-subsystem levels (`IRON_LOG=edge=debug`).
