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

| Level | Command | Hardware | When |
|---|---|---|---|
| 1 Unit | `cargo test` / `npm test` (UI) | No | Every commit |
| 2 Integration | `cargo test --features integration` | No (Docker) | Every commit, CI |
| 3 Simulation | `iron test --sim` | No | Development, CI |
| 4 Field | `iron field` | Yes | On-site commissioning ([field-verification.md](field-verification.md)) |

The TDD workflow these levels support is described in
[guides/tdd.md](../guides/tdd.md).

Two things tie the levels to the specs. Every requirement carries an
identifier and the level that proves it ([requirements index](../requirements.md)),
and a test names the identifiers it covers — `req_alm_005_to_008_…` for a
range, `req_ntf_014_017_…` for several, `req_api_009_req_sec_003_…` across
specs, or a conformance case's `requirement:` field. And the language-neutral
[conformance vectors](../../conformance/README.md) — diagnostics, expression
results, register decoding, publish decisions, command acceptance — run as
part of Level 1; they are the cases an implementation is written against.
The gates that enforce both are in [operations.md](operations.md).

## Level 1 — Unit tests

Pure logic, no external dependencies. What gets tested and why it matters:

```rust
// Deadband — including the alarm-crossing override (see edge-agent.md)
#[test]
fn publishes_when_alarm_limit_crossed_within_deadband() {
    // 179.8 → 180.2 is only 0.4 with deadband 0.5 — but it crosses HIGH at 180.0
    let f = filter_with(deadband: 0.5, alarm_limits: &[180.0]);
    assert!(f.should_publish(sample(180.2)));
}

// Engineering conversion — unit errors have caused real accidents
#[test]
fn converts_midpoint() { assert_eq!(convert_ai(12.0, 4.0, 20.0, 0.0, 200.0), 100.0); }

#[test]
fn out_of_range_raw_clamps_and_degrades_quality() {
    let s = convert(3.5 /* broken wire */, scaling(raw: [4, 20], engineering: [0, 200]));
    assert_eq!(s.value, 0.0);
    assert_eq!(s.quality, Quality::Uncertain);
}
```

```rust
// Tag engine: update state, notify exactly the subscribers of that tag
#[tokio::test]
async fn tag_update_notifies_subscribers_only() {
    let engine = TagEngine::new();
    let mut rx = engine.subscribe("reactor_01.temperature");
    let mut other = engine.subscribe("reactor_01.pressure");
    engine.update(sample("reactor_01.temperature", 87.5, Quality::Good));
    assert_eq!(rx.recv().await.unwrap().value, 87.5);
    assert!(other.try_recv().is_err());
}

// RBAC behavior is tested explicitly — "probably works" is not acceptable
#[test]
fn viewer_role_cannot_send_any_command() {
    let svc = CommandService::for_test();
    let res = svc.submit(viewer_user(), "pump_01.start", Value::Bool(true));
    assert!(matches!(res, Err(CommandError::Unauthorized)));
}
```

The same `iron-domain` crate is tested once and reused by edge, server,
validator, and simulator — the alarm state machine and deadband tests above
run in every target. The expression evaluator
([expressions.md](expressions.md)) is tested here too, and it is
[fuzzed](#fuzzing) like every other parser of untrusted input. UI components are tested without a browser engine via Vitest +
Testing Library: mount the component, feed it a tag update, assert on DOM:

```ts
test('BAD quality renders a visual warning', async () => {
  const { container } = render(Gauge, { tag: 'reactor_01.temperature' })
  tagStore.apply({ tag: 'reactor_01.temperature', value: 0.0, quality: 'BAD' })
  await tick()
  expect(container.querySelector('[data-tag="reactor_01.temperature"]'))
    .toHaveClass('quality-bad')
})
```

## Level 2 — Integration: the chain test

Runs against iron-edge (simulate mode) and the in-process transport and SQLite
stores. The NATS and TimescaleDB stack in the chain test below is the plant
tier's: not built ([deferred.md](../business/deferred.md)). The most important test in the system traces one signal through every
layer:

```
Simulated sensor value
  → iron-edge: conversion, quality, deadband
  → NATS JetStream publish
  → iron-server: tag engine → subscription fan-out → WebSocket frame
  → browser DOM: value visible
```

```rust
#[tokio::test]
#[cfg_attr(not(feature = "integration"), ignore)]
async fn signal_flows_from_edge_to_browser_full_chain() {
    let stack = TestStack::up().await;            // NATS + TimescaleDB + iron-edge (sim)
    let mut ws = stack.websocket("/dashboard/reactor_01").await;
    stack.simulator.set_tag("reactor_01.temperature", raw(14.4), Quality::Good);
    // the tag declares scaling raw [4, 20] → engineering [0, 200]: 14.4mA → 130.0°C
    let frame = ws.next_update("reactor_01.temperature").await;
    assert_eq!(frame.value, 130.0);
    assert_eq!(frame.quality, Quality::Good);
}

#[tokio::test]
#[cfg_attr(not(feature = "integration"), ignore)]
async fn quality_degrades_to_bad_when_polling_stops() {
    let stack = TestStack::up().await;
    let mut ws = stack.websocket("/dashboard/reactor_01").await;
    stack.simulator.stop_tag("reactor_01.temperature");
    let frame = ws.next_update_after(tag_timeout()).await;
    assert_eq!(frame.quality, Quality::Bad);
}
```

The browser half of the chain — "the frame became a visible value" — is
covered at the widget level by Vitest (above). Browser system tests
(Playwright) against the same stack are *deferred* — slow, brittle, and so
far unnecessary — with their trigger in
[business/deferred.md](../business/deferred.md).

Other required integration scenarios: network loss → SQLite buffer → replay
with no historian gap, with live samples not delayed by the replay; alarm
ACTIVE at edge → escalation notification → acknowledgment propagates to all
connected clients; command lifecycle ISSUED→CONFIRMED including feedback
timeout → FAILED.

Two groups exist to pin down contracts rather than features:

- **Both bindings, both engines.** The transport contract tests
  ([transport.md](transport.md)) run against the in-process binding and
  against NATS; the storage contract tests ([historian.md](historian.md))
  run against SQLite and against TimescaleDB. A behavior that differs
  between them is a bug.
- **Commands that must not execute.** A command issued while the edge is
  offline never executes after reconnect; a duplicate id executes once; an
  expired TTL, a clock offset beyond the TTL, and a config-hash mismatch are
  each rejected with a named reason ([command-path.md](command-path.md)).

And one that guards the central guarantee: a CI check on the crate
dependency graph fails if any READ-path crate depends on the Command Service
or the driver write API
([read-write-separation.md](read-write-separation.md)).

## Level 3 — Simulation scenarios

Deterministic, time-accelerated YAML timelines. Same scenario, same result,
every time. Scenarios are also *generated* from tag specs
(`iron generate scenarios` — see [vision/spec-driven.md](../vision/spec-driven.md)).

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

```yaml
# test/sim/scenarios/network_loss.yaml
timeline:
  - { t: 5s,  fault: nats_disconnect }
  - { t: 5s–25s, set: { reactor_01.temperature: 170 } }
  - { t: 25s, fault: nats_reconnect }
assertions:
  - after: nats_reconnect
    expect_historian_gap: false
    expect_buffer_cleared: true
```

Fault injection vocabulary: `nats_disconnect/reconnect`, `plc_timeout`,
`sensor_out_of_range`, `clock_skew`. A project's PLC program in Structured
Text runs inside these same scenarios ([plc-logic.md](plc-logic.md)).

A scenario sets tags in **engineering units** and refers to an alarm as
`<tag path>.<alarm name>`. Implemented so far: `set` and, with a PLC program,
`command` on the timeline; alarm states (`active` / `normal`) and tag values
in assertions; fault injection and
historian assertions are specified below and not yet built. `sim://`
generators ([protocol-drivers.md](protocol-drivers.md#simulator-addressing))
feed a scenario only when the project has a PLC program; otherwise a tag has a
value only once the timeline sets it.

```bash
iron test --sim                          # all scenarios
iron test --sim --object reactor_01
# ✅ reactor_startup    (1.8s)
# ✅ high_temp_alarm    (0.4s)
# ❌ sensor_failure     — quality expected BAD, got UNCERTAIN at t=8s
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
  samples holds a gap, a lapse, or no value; when no rule command was
  issued, or one ended in any state but `CONFIRMED`; or when the process
  log holds an error line. `REQ-TST-011 ci`
- A soak result MUST be published as a measurement of the environment it
  names — host CPU, hypervisor, VM size, guest OS, image, and package
  version, as `report.md` lists them — and never as the performance of
  other hardware: a run in an x86_64 VM says nothing about an arm64 board.
  A release is called soak-tested only after a 72 h run of its own package
  passed. `REQ-TST-012 review`

## CI pipeline

```yaml
# .github/workflows/test.yml
jobs:
  unit:        { steps: [cargo test, npm test] }
  integration: { services: [nats, timescaledb], steps: [cargo test --features integration] }
  simulation:  { steps: [iron test --sim] }
  fuzz:        { toolchain: pinned nightly, steps: [cargo fuzz run <target> -- -max_total_time=60] }
  deps:        { steps: [cargo deny check] }
  drift:       { schedule: nightly, steps: [iron diff --target production] }
```

`iron field` is never in CI — it requires physical hardware and runs on-site.

## Coverage map

```
Layer                    Unit   Integration   Simulation   Field
─────────────────────────────────────────────────────────────────
Browser DOM              Vitest     (deferred)    —          —
WebSocket protocol       ✅         ✅            —          —
Tag engine / Alarm mgmt  ✅         ✅            ✅          —
iron-domain (shared)     ✅         ✅            ✅          —
NATS transport           —          ✅            ✅          —
Edge logic (Rust)        ✅         ✅            ✅          —
Protocol drivers         ✅ (mocks) ✅ (simulators) —          —
Physical signals          —          —            —          ✅
```

Protocol drivers test against software simulators (diagslave for Modbus,
asyncua for OPC UA, snap7 for S7, Mosquitto for MQTT) — core drivers in `cargo test`,
community plugin drivers through `iron test --driver`
([extensions.md](extensions.md)). Phase 3 adds hardware-in-the-loop:
a physical PLC bench wired to CI, exercised on every driver change.
