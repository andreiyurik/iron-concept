---
status: proposed
type: decision
---

# ADR 0040 — An untrusted clock is marked; a full disk pauses history, never alarms

## Context

A farm box is often a Raspberry Pi with no battery-backed RTC, on an
SD card or a small SSD, unattended and sometimes offline. It boots with
the clock its last shutdown left until NTP syncs, which an offline site
never does, and its data disk fills when the retention outgrows it.
Before this decision a write the historian could not make stopped the
intake, so the site restarted in a loop on a full disk and no alarm was
journaled or notified; and samples taken on a wrong clock were stored
as if right.

## Decision

- **Mark, don't hold.** Until the OS reports the clock synchronized by
  NTP or set from an RTC that kept its time, every sample is
  `clock_suspect`, and `clock.trusted` says so
  ([edge-agent.md](../specs/edge-agent.md#time),
  [deployment.md](../specs/deployment.md#the-clock)). The check is
  `timedatectl` and `/sys/class/rtc/*/{hctosys,since_epoch}`, Linux
  only; a check that cannot run leaves trust unknown and marks nothing.
- **Alarm transitions never go back in time** per alarm, seeded from the
  journal, so a clock behind the journal cannot leave a condition stuck.
- **The unit is ordered after `time-set.target`**, not `time-sync.target`.
- **History gives way first.** The historian stops storing below a
  reserve (the smaller of 1 GiB and a tenth of the disk, counting pages
  free inside `historian.db`) or on `SQLITE_FULL`; the batch still
  reaches the tag engine, the journal, and the notifier, and is
  acknowledged. A priority-1 system alarm says so and is notified; the
  first write that succeeds again stores a gap over the hole
  ([historian.md](../specs/historian.md#when-the-data-disk-is-nearly-full)).
- **The gap is opened when history stops, not remembered.** An open gap in
  `historian.db` is stored below the reserve before the first message it
  covers is acknowledged, so a restart, a kill, or a power cut cannot turn
  the hole into a held value (`REQ-HIS-020`). It is an ordinary gap row whose
  end is the largest timestamp: no new table, and a backup carries it with
  the history it belongs to.

## Alternatives

- **Hold samples until the clock is trusted** — an offline site would
  hold them forever, and restamping from a monotonic clock is
  machinery for a case the mark already makes honest.
- **Trust `hctosys` alone** — a battery-less RTC restarts near 1970 and
  still sets the clock at boot.
- **Wait for `time-sync.target`** — an offline site would never start.
- **Call `adjtimex` directly** — needs `unsafe`, which is forbidden.
- **Prune the oldest history to fit the disk** — a second retention
  policy keyed on size, competing with the declared one.
- **Derive the hole at the start from the last stored sample** — nothing to
  write, but a healthy stop looks the same, so every restart would widen its
  gap, and a refused replay older than that sample would stay hidden.
- **Record the hole in the alarm journal** — a second store to agree with the
  first across a crash and a backup, and history read while the disk is
  still full would show the last value until it lapsed.
- **Reserve a page in advance** — the write-ahead log needs room as well, so
  it guarantees nothing that the reserve does not already make likely.
- **Leave batches unacknowledged while full** — the edge buffer on the
  same disk would fill next, and alarm events would wait with samples.

## Trade-offs

- An offline site without an RTC marks every sample for good, and its
  rollups read `UNCERTAIN`; that is the truth, and an RTC fixes it.
- Data taken while history is paused is lost from history; alarms and
  their journal are not.
- A disk that goes from above the reserve to no free byte at all between two
  batches can refuse the open gap too. The server then stops with nothing
  acknowledged; the alarm journal could not have recorded the `full` alarm on
  that disk either.
- An IRON from before the open gap reads it as a gap that never ends and does
  not close it: values stored later are listed, but none is carried forward
  or counted in an aggregate. Start the newer version once with room on the
  disk before going back to an older one.
- After a restart the gap ends by the clock of the first write alone. When
  that clock is behind the start of the gap, the gap is a single point: a
  query inside the hole then shows nothing, neither a gap nor an old value.
- The reserve is not configurable; a site that needs another one waits
  for a measured case.
- Shelve expiry stays a wall-clock time ([alarm-engine.md](../specs/alarm-engine.md#operator-actions)).

## Revisit when

- A site needs alarm events or journal entries marked like samples.
- A field case shows the reserve too small or too large for the
  stores that share the disk.
