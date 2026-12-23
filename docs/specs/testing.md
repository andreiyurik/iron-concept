---
status: draft
type: spec
depends-on: [edge-agent, alarm-engine, cli, field-verification]
---

# Testing

An automation engineer should never need physical access to a PLC to develop,
test, or validate a system. Traditional SCADA testing — configure in the vendor
tool, connect a real PLC, eyeball the screen, sign a paper checklist — is not
repeatable, not versioned, and not automatable. IRON replaces it with four
levels; only the last one touches hardware.

| Level | Command | What it needs | When |
|---|---|---|---|
| 1 Unit | `cargo test` | Nothing | Every commit |
| 2 Integration | `cargo test`, `npx playwright test` in `ui/` | Nothing; independent devices and a browser in CI | Every commit, CI |
| 3 Simulation | `iron test --sim` | Nothing | A project's own tests, on a laptop and in its CI |
| 4 Field | `iron field`, specified and not built | The real equipment | Commissioning ([field-verification.md](field-verification.md)) |

`scripts/check` runs every gate that needs no browser and no other program.
How the levels are used while building IRON: [guides/tdd.md](../guides/tdd.md).

Two things tie the levels to the specs. Every requirement carries an
identifier and the level that proves it ([requirements index](../requirements.md)),
and a test names the identifiers it covers — `req_alm_005_to_008_…` for a
range, `req_ntf_014_017_…` for several, `req_api_009_req_sec_003_…` across
specs, or a conformance case's `requirement:` field. And the language-neutral
[conformance vectors](../../conformance/README.md) — diagnostics, expression
results, register decoding, publish decisions, command acceptance — are the
cases an implementation is written against. The gates that enforce both are in
[operations.md](operations.md).

## Level 1 — Unit tests

Pure logic, with no clock, disk, or network: conversion and quality, the
deadband with its alarm-crossing override, the alarm state machine,
expressions, permissions, the validator. Most of it lives in `iron-domain`,
which edge, server, validator, and simulator share, so one test covers all four.

Where a case is language-neutral, it is a conformance vector that the test
reads, not a literal in the test:

```yaml
# conformance/publish.yaml
  - name: an alarm-limit crossing inside the deadband still publishes
    config: { deadband: 0.5, max_publish_interval: 60, alarm_limits: [180] }
    last_published: { t: 0, value: 179.8, quality: GOOD }
    steps:
      - { t: 1, value: 179.9, quality: GOOD, publish: false }
      - { t: 2, value: 180.2, quality: GOOD, publish: true, requirement: REQ-EDG-003 }
      - { t: 3, value: 180.4, quality: GOOD, publish: false }
      - { t: 4, value: 179.9, quality: GOOD, publish: true, requirement: REQ-EDG-003 }
```

A parser of untrusted input is also [fuzzed](#fuzzing).

## Level 2 — Integration

Real parts together, started inside the test: the runtime with its SQLite
stores in a temporary directory, its HTTP API and WebSocket on a free port,
and simulated or software devices. No container and no service has to be
installed for `cargo test`.

- **The whole chain.** `crates/iron-runtime/tests/` starts a site as
  `iron server` does and reads it as a browser does. `ui/e2e/` goes on to the
  pixel: Playwright drives a real Chromium against the built `iron` binary,
  and Firefox for the editor's keys.
- **Failures.** A frozen server, a killed server, a browser offline, a full disk,
  a restart with a command in flight, and a device that stops answering each have
  a test. What must be shown or stored then is in the spec of that part.
- **Commands that must not execute.** Late, repeated, forbidden, or sent
  while the edge is away: each is refused with a named reason
  ([command-path.md](command-path.md)).
- **Contracts.** The transport and storage tests hold the one binding and the
  one engine that are built to their contracts
  ([transport.md](transport.md), [historian.md](historian.md)).
- **Devices IRON did not write.** Drivers run in CI against independent
  implementations of their protocol: diagslave for Modbus, Snap7 for S7,
  asyncua for OPC UA, Mosquitto for MQTT. A driver tested only against IRON's
  own fake would prove that two mistakes agree. None of them is a real PLC.

`scripts/crate-graph.py` guards the central guarantee on every commit: it
fails if a READ-path crate can reach the Command Service or a driver's write
handle ([read-write-separation.md](read-write-separation.md)).

## Level 3 — Simulation scenarios

Deterministic, time-accelerated YAML timelines. Same scenario, same result,
every time. `iron generate scenario NAME` writes a small one that passes, to edit.

```yaml
# test/sim/scenarios/high_temp_alarm.yaml
name: high_temp_alarm
timeline:
  - t: 0s
    set: { reactor_01.temperature: 190 }   # above HIGH (180)
  - t: 2s
    set: { reactor_01.temperature: 200 }   # above HIGH_HIGH (195)
assertions:
  - at: 1s
    expect: { reactor_01.temperature.high: active, reactor_01.temperature.high_high: normal }
  - at: 3s
    expect: { reactor_01.temperature.high_high: active }
```

A scenario sets tags in **engineering units** and refers to an alarm as
`<tag path>.<alarm name>`. The timeline takes `set` and, with a PLC program,
`command`; an assertion expects an alarm state or a tag's value. A project's PLC program in Structured Text runs inside the same scenarios
([plc-logic.md](plc-logic.md#executing-it-in-a-scenario)). Only then do `sim://`
sources and `simulate:` generators
([protocol-drivers.md](protocol-drivers.md#simulator-addressing)) feed a scenario; without a program a tag has a value once the timeline sets it.
Injected faults are *deferred* ([deferred.md](../business/deferred.md)).

- An assertion MUST tell what the operator is told, by the server's own rules
  for `suppressed_when`
  ([alarm-engine.md](alarm-engine.md#suppression-at-the-server)). An alarm is
  `normal` while it is not raised, suppressed or not; `active` when it is raised
  and not suppressed; `suppressed` when it is raised and suppressed. A failed
  assertion names the state it got, and an unknown state is refused with these
  three. `REQ-TST-013 unit`

```bash
iron test --sim
```

```text
✅ both_failed_stop
❌ no_feedback_starts_standby
   at 4.5s: expected pump_2.running true, got false
1 passed, 1 failed
```

## Fuzzing

A device that answers garbage and a configuration file nobody reviewed are
both untrusted input. Neither may crash or stall a role: a malformed input
gets an error, never a panic, a hang, or an exhausted heap. The examples
above test the cases someone thought of; fuzzing tests the rest.

- Every parser of untrusted input MUST have a fuzz target in `fuzz/`
  (cargo-fuzz with libFuzzer), and a pull request that adds such a parser
  MUST add its target. The targets today: Modbus TCP frame reassembly and
  reply parsing, the search for an RTU answer, and the Modbus and S7 clients
  reading a byte stream; the YAML
  subset parser together with the edit operations; a PLC program from its
  Structured Text through a scenario, and from an imported PLCopen XML file
  out and in again; validation, manifest
  building, and simulation over arbitrary project files; the expression
  parser, evaluator, and device-type expansion; `modbus://`, `s7://`, and `sim://`
  sources, durations, and literal-host segments; register decoding,
  scaling, and the alarm detector. `REQ-TST-001 ci`
- For every input a target MUST return without a panic within 10 s, with
  no single allocation above 512 MB and at most 2 GB resident. libFuzzer
  enforces the limits (`-timeout=10 -malloc_limit_mb=512 -rss_limit_mb=2048`);
  a violation is a failure like a panic. The two targets that compile Structured
  Text run without leak detection: IronPLC leaks a few hundred bytes per
  compilation by design. `REQ-TST-002 ci`
- Where a spec promises a property of a parser's output, its target MUST
  assert that property on every input, not only the absence of a crash:
  the frames taken from a Modbus stream do not depend on how the stream
  was split into reads, an RTU answer has the CRC, unit, and length asked for, and a reply that parses carries exactly the
  requested number of values, and an S7 answer the requested items at their
  requested length ([protocol-drivers.md](protocol-drivers.md));
  an expression's value is finite and its quality is the worst of its
  inputs, and a non-`GOOD` input never suppresses
  ([expressions.md](expressions.md)); an edit that succeeds leaves the file
  inside the YAML subset, reads back as exactly the value it wrote, and
  leaves every other scalar as it was
  ([config-lifecycle.md](config-lifecycle.md)); a parsed `modbus://` or `s7://`
  source written back canonically parses to the same source, every literal
  host yields a valid path segment, a generator yields finite values of
  its declared kind, and a duration is never negative; a program imported from XML, exported, and
  imported again changes nothing; an alarm transition
  always changes the state and is timed between the samples that caused
  it. `REQ-TST-003 ci untested`
- CI MUST run every target for 60 s on every pull request and every push
  to `main`, starting from seed corpora that `scripts/fuzz-seeds.py`
  derives from the [conformance vectors](../../conformance/README.md) and
  `examples/greenhouse/`. A failure fails the job, and the input that
  caused it MUST be kept as a build artifact. `REQ-TST-004 ci`
- A failure found by fuzzing MUST be fixed together with a regression test
  that replays the input and is named for the violated requirement, and
  with a conformance vector when the behavior is specified. `REQ-TST-005 review`

The corpora are derived, not committed (`fuzz/corpus/` is ignored), so the
seeds cannot drift from the vectors. The 60 s budget is a **target**: a
trade between CI time and depth, not a claim of coverage. Longer runs are
a local command: `cargo +nightly fuzz run <target>` after
`python3 scripts/fuzz-seeds.py`. cargo-fuzz needs a nightly compiler; the
fuzz job pins one, and `fuzz/` is its own Cargo workspace so that the
workspace builds and tests on the pinned stable compiler without it.

## Dependency checks

What IRON ships includes every crate it compiles in, so the dependency
graph is held to the same gates as IRON's own code. The policy lives in
`deny.toml` at the repository root and is checked by
[cargo-deny](https://github.com/EmbarkStudios/cargo-deny).

- CI MUST run `cargo deny check` against `deny.toml` on every pull request
  and every push to `main`, for the workspace and for `fuzz/`, and fail on
  any error. `REQ-TST-006 ci`
- Every dependency of a shipped binary MUST be available under a license
  on the `deny.toml` allow list. The list holds only permissive licenses
  that permit distributing IRON under Apache-2.0
  ([ADR 0005](../decisions/0005-apache-2-license.md)); copyleft licenses
  are not on it. The one exception, by crate name, is the MPL-2.0 OPC UA
  client, whose licence covers its own files only
  ([ADR 0051](../decisions/0051-opc-ua-client.md)). The `.deb` carries
  the licence and the source address of every crate in the binary, in
  `/usr/share/doc/iron/copyright`. Dev-dependencies are not shipped and are not checked. `REQ-TST-007 ci`
- A RustSec advisory — vulnerability, unsound, or unmaintained — against
  any crate in the graph, or a yanked crate version in the lockfile, MUST
  fail CI. `REQ-TST-008 ci`
- Crates MUST come from crates.io, or from a Git repository that `deny.toml`
  names in `allow-git` and the manifest pins to a release tag; any other Git
  dependency or registry fails CI. The one such repository is IronPLC
  ([ADR 0053](../decisions/0053-plc-logic-in-structured-text.md)). `REQ-TST-009 ci`
- An exception MUST be an entry in `deny.toml` that names one crate (a
  license allowed for that crate alone) or one advisory identifier (an
  ignored advisory, with a `reason` and an `expiry` date), and the pull
  request that adds it MUST state why it is safe. An exception is never a
  wider allow list. `REQ-TST-010 review`

Duplicate versions of a crate are not banned: no duplicate in the graph is
a correctness risk today, and a ban costs churn on every upgrade. A ban is
added, with its reason in the pull request, when a duplicate becomes one.

## Soak

A soak runs the package for days, not seconds: what grows, what restarts,
and what goes missing only shows over time. `scripts/soak.py run <deb>`
boots a Debian cloud image under QEMU/KVM on x86_64, installs the package
as a site would ([deployment.md](deployment.md#the-package)), runs the
greenhouse template on the simulator with zone 1's temperature swinging
across the vent rule's thresholds, and samples it every few minutes. It
writes `samples.jsonl`, `samples.csv`, and `report.md` under `target/soak/`.
It needs a host with KVM and is run by hand, never in CI.

- The soak MUST fail when any sample could not be taken or found the
  service not running; when systemd restarted it or its watchdog fired;
  when resident memory or open file descriptors, after a warm-up, grew
  beyond the bounds the run states; when a history window between two
  samples holds a gap, a lapse, or no value; when no command of a
  rule or a schedule was `CONFIRMED`, or one ended in any state but that and
  `EXECUTED`, the last state of a command without feedback; or when the
  process log holds an error line. `REQ-TST-011 ci`
- A soak result MUST be published as a measurement of the environment it
  names — host CPU, hypervisor, VM size, guest OS, image, and package
  version, as `report.md` lists them — and never as the performance of
  other hardware: a run in an x86_64 VM says nothing about an arm64 board.
  A release is called soak-tested only after a 72 h run of its own package
  passed. `REQ-TST-012 review`

## What CI runs

Every pull request passes all of these; the files are in `.github/workflows/`.

| Check | What it proves |
|---|---|
| check, aarch64 | `scripts/check` on x86_64, and `cargo test` on arm64 |
| diagslave, snap7, asyncua, mosquitto | Each driver against an implementation IRON did not write |
| e2e | The UI: its types, and its behavior in a real browser against the built program |
| fuzz, lint | Every parser of untrusted input, 60 s each, and the lints of `fuzz/` |
| deny | Licences, advisories, and sources of every Rust crate |
| package | The `.deb` builds for amd64 and arm64; the amd64 one installs, upgrades, and goes back |

No check touches a real PLC, and none runs for long: that is what
[Level 4](field-verification.md) and the [soak](#soak) are for.
