---
status: proposed
type: decision
---

# ADR 0041 — Schedules: rules that run on the box's local clock

## Context

[ADR 0039](0039-the-automatic-operator.md) gave a farm rules on tag
conditions and left time-of-day writes in
[deferred.md](../business/deferred.md). The same farm wants "lights on
06:00–20:00 on weekdays" and "close the valve at 2 am", and no tag holds
the time of day. A wrong schedule moves a machine as surely as a wrong
condition, and the clock on a farm box is often wrong at boot
([ADR 0040](0040-an-untrusted-clock-and-a-full-disk.md)).

## Decision

- **A schedule is a rule.** It replaces `when` with plain data — a window
  (`from`, `to`) or a moment (`at`), and optional `days` — and keeps the
  rest: declared under its command, once per change, every check,
  `rule:<path>`, manual mode. No second language, no new file, nothing
  new on the WRITE path.
- **A window is level, an `at` is an edge.** A window is a rule that is
  active while the local time is inside it, so it reuses the rule's
  state machine. An `at` fires once when the local clock passes it.
- **Local time is the box's OS time zone**, read once at start through
  [`jiff`](https://docs.rs/jiff/1.1.1), which reads the system tzdb.
  DST follows from comparing local times: a skipped time takes effect at
  the first local time after it; a repeated hour fires an `at` once.
- **Hold while the clock is untrusted; never replay.** A window re-asserts
  its value once when the server starts or the clock becomes trusted
  inside it — as a condition rule that already holds does. An `at`
  missed while the server was down or the clock untrusted is skipped.

The MUSTs are in [command-path.md](../specs/command-path.md#schedules).

## Alternatives

- **A `time_zone` field in config** — no site-wide config file exists;
  a sixth file kind for one field, and a second place that can disagree
  with the OS that stamps the logs.
- **Hand-written TZif and POSIX TZ parsing** — two hundred lines of
  calendar code to own instead of one maintained, MIT-licensed crate.
- **Cron syntax** — a second mini-language.
- **Replay a missed `at` after a power cut** — "close the valve" hours
  late may undo what the operator did meanwhile.
- **Re-assert an `at` like a window** — the same problem, every restart.
- **Skip a window while the clock is untrusted** — an offline box
  without an RTC would never run its lights.

## Consequences

- A new dependency, `jiff`, in `iron-runtime` only; the evaluation stays
  pure in `iron-domain::schedule` and is pinned by vectors.
- A box left in UTC runs the lights in UTC; the start log and
  `iron explain` say which time base is used.
- A window wholly inside a DST gap does not hold that day; one wholly
  inside a repeated hour opens twice.
- An `at` is late, not lost, when evaluation stalls past it.

## Revisit when

- A site needs a schedule combined with a condition, sunrise-relative
  times, or holidays ([deferred.md](../business/deferred.md)).
- A site runs its server in a zone other than its own.
