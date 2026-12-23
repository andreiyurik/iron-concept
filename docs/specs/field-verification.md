---
status: draft
type: spec
depends-on: [tag-model, command-path, cli, protocol-drivers, api, security]
---

# Field Verification (`iron field`)

The bridge between simulation and production — and the feature that exists in
no other SCADA platform.

When hardware is connected, every tag must be verified: the physical signal
reaches the system, the engineering conversion is correct, the wiring matches
the configuration. Traditionally this is done with Excel spreadsheets, paper
checklists, and a radio. In IRON it is a first-class product workflow with
results stored in Git.

## The two-window workflow

The commissioning engineer connects a laptop and opens two browser windows fed
by the same live tag stream:

```
Window 1: /dashboard/reactor_01          Window 2: /field
┌─────────────────────────────┐          ┌──────────────────────────────────────┐
│  Mnemonic with live values  │          │  Field Verification   [AI][DI][AO][DO]│
│  Temperature: 87.5°C ● GOOD │          │  Tag              Val     Qual  Done  │
│  Pump 01:     RUNNING ● GOOD│          │  reactor_01.temp  87.5°C   ✅    ✅   │
│                             │          │  pump_01.running  FALSE    ✅    ⬜   │
│  "Does the signal make      │          │  pump_02.running  FALSE    ⚠️    ❌   │
│   sense in process context?"│          │  "Have I verified every single tag?" │
└─────────────────────────────┘          └──────────────────────────────────────┘
```

```
Technician (radio):  "Closing DI-003 now."
Engineer (browser):  watches pump_01.running: FALSE → TRUE   ✅
                     clicks ✅ in /field, glances at the mimic — pump shows RUNNING
                     "Good, next."
```

The mimic confirms the signal makes sense in context. The field table confirms
every tag has been verified systematically. Neither alone is sufficient;
together they are complete.

## Verification protocols by signal type

The protocol for each tag is **derived from its spec** — signal type, range,
and scaling come from `config/tags/`, so the checklist writes itself.

**AI — analog input** (a tag that declares `signal: 4-20mA` and its `scaling`):

```
TAG: reactor_01.temperature   Range: 4mA = 0°C, 20mA = 200°C
Step 1: Apply 4mA.   → Reading: 0.1°C    [tolerance ±1°C]  ✅
Step 2: Apply 20mA.  → Reading: 199.8°C                    ✅
Step 3: Apply 12mA.  → Reading: 100.2°C                    ✅
```

**DI — digital input:**

```
Step 1: Ensure DI-003 OPEN.   → Reading: FALSE  ✅
Step 2: Close DI-003.         → Reading: TRUE   ✅
```

**AO / DO — outputs.** These are WRITE operations and run through the full
command path with explicit authorization:

```
TAG: pump_01.start_cmd
⚠️  WRITE OPERATION — requires role: operator
Step 1: IRON will energize DO-005 for 2 seconds.
        Authorized by: aigerim@plant.kz
        Confirm pump starts at field.  → ✅
```

## Normative rules

- AI/DI verification performs no writes — safe to run at any time.
- AO/DO verification requires the `operator` role minimum; every pulse is an
  audited command with the standard lifecycle
  ([command-path.md](command-path.md)).
- Tags wired to protective functions require the `engineer` role and an
  explicit `--allow-safety` flag; IRON never exercises an E-stop circuit —
  safety loop proof tests follow the plant's own safety procedures.
- A verification session is resumable: progress persists, and the report
  distinguishes verified / failed / skipped / pending.

> **Status:** `iron probe` exists ([ADR 0037](../decisions/0037-commissioning-probe.md)).
> The AI/DI checklist at `/field`, its session, `iron field`, and the
> report are specified below and pending. AO/DO verification is not
> specified for v1. A recorded result carries the session's user, like an
> alarm action ([security.md](security.md#who-acts)).

## Before the checklist: `iron probe`

The first five minutes with an unknown Modbus device: which addresses
answer, and in which word and byte order a 32-bit value is sent. The
datasheet is often wrong or missing; the device itself is not.

```bash
iron probe 192.168.1.50                          # holding registers 0–15, unit 1
iron probe 192.168.1.50:502 --unit-id 3 --holding 0-63 --coil 0-31
iron probe 192.168.1.50 --at holding/4 --expect 23.5          # which order reads 23.5?
iron probe gh_node_1 --expect zone_1.air_temperature=23.5     # a configured tag: its address, type, scaling
iron probe gh_node_1 --expect zone_1.air_temperature=23.5 --write   # put the order on its source
```

The host is `HOST`, `HOST:PORT`, or a connection name from
`config/connections.yaml`, whose host, port, and unit are then used. A plain
word that is neither a connection nor a host the network knows is refused
with the closest connection's name. A device
on a serial port or an RTU gateway is probed by its connection name, one unit
at a time ([protocol-drivers.md](protocol-drivers.md#modbus-rtu)). A scan
reports, per table and address, the value, a Modbus exception with its
meaning, or that the address was not scanned because a cap was reached.
With `--at TABLE/ADDRESS` it reads one register pair and shows it as
`float32` and `int32` under each order `ABCD`, `CDAB`, `BADC`, `DCBA`
([protocol-drivers.md](protocol-drivers.md#modbus-addressing)); a tag of
another type is read and shown as that type only. `--expect` gives the
value a person reads on the device's display or on a reference
instrument, and ranks the candidates by their distance from it;
`--expect TAG=VALUE` reads the configured tag's address as the tag's type
and compares in engineering units, through the tag's `scaling` when it has
one. A `bool` tag has no order to find and is refused. The answer ends
with `source` and `type` lines, ready to paste, whose `source` carries the
chosen `order`. `iron probe` is also the MCP tool `probe`
([agent-interface.md](agent-interface.md)); the person or agent running it
answers for whether that device may be read.

- A probe MUST send read function codes only — 1 (coils), 2 (discrete
  inputs), 3 (holding registers), 4 (input registers) — on one connection,
  with one request in flight. No option, argument, or answer from the
  device makes it send another function code. `REQ-FLD-001 integration`
- A probe MUST stay inside fixed caps that no option raises: at most 256
  addresses in one range, at most 64 requests in one run, and at least
  100 ms between the start of one request and the next (`--interval`
  may only make it slower). An address left when a cap is reached is
  reported as not scanned, never guessed. Without a range, `--at`, or a
  tag, a probe reads holding registers 0–15 and nothing else. In RTU one more
  read comes first, of the same start and one register fewer (of a single
  one, one more), to get in step with the unit
  ([protocol-drivers.md](protocol-drivers.md#modbus-rtu)). `REQ-FLD-002 integration`
- A probe MUST say, before it connects, that it reads from a live device,
  which host and port (or serial port) and unit, and its caps (on stderr, and as `notice` in
  the JSON answer). A scan reads blocks of at most
  16 registers or 64 bits, and a block answered with an exception is
  halved until the exception is pinned to its addresses. `REQ-FLD-003 integration`
- Ranking MUST order the candidates by absolute distance from the
  expected value, a value that is not finite last, and MUST call a
  candidate a match only when it lies within 1% of the expected value or
  within 0.01 of it, whichever is larger. The snippet and `--write` use
  the best match; with no match there is no suggestion and `--write` is
  refused. `REQ-FLD-004 unit`
- `--write` MUST change the project only through the edit operations
  ([config-lifecycle.md](config-lifecycle.md)), and only with
  `--expect TAG=VALUE`: it sets the configured tag's `source` to the same
  text with the chosen `order`, keeping its other parameters. When the
  order the tag already reads with gives the same value, nothing is
  written. A result that does not validate is not written, and its
  diagnostics are the answer. A new tag is written by pasting the snippet,
  or by `iron generate from-io-list`. `REQ-FLD-005 integration`

## The checklist: `/field`

`iron server` and `iron dev` serve the checklist at `/field`, fed by the
same live tag stream as the dashboard. It lists every tag that reads a
device — a tag with a `source` that is not `sim://`; derived and
simulator-only tags have nothing to wire — with its steps, the live value
and quality, and a **pass**, **fail**, and **skip** button per step. Under
`iron dev` the values come from each tag's `simulate:` generator, so the
workflow can be rehearsed before the hardware arrives.

- The steps of a tag MUST be derived from its spec. A `bool` tag is a DI
  with two steps, `off` (expected `false`) then `on` (expected `true`). A
  numeric tag is an AI with three steps at 0%, 100%, and 50% of its span —
  `low`, `high`, `mid` — whose expected engineering values come from
  `scaling.engineering` when the tag has `scaling`, else from `range`, and
  whose tolerance is 0.5% of that span. `signal` only words the
  instruction: `4-20mA` says "Apply 4 mA" (and 20 mA, 12 mA), `0-20mA` and
  `0-10V` likewise, `dry-contact` says "Open the contact" and "Close the
  contact"; any other signal, or none, says "Bring the input to" the
  expected value. `REQ-FLD-006 unit pending`
- Recording a result MUST be a `POST` with a JSON body
  ([api.md](api.md#field-verification)), and MUST store with the step's
  result its expected value and tolerance, the value and quality the
  server holds for the tag at that moment — never a value the page
  sends — the time, the identity `local`, and an optional note. `REQ-FLD-007 integration pending`
- The session MUST persist in the data directory as `field.json`, written
  whole to a temporary file that is then renamed, so a crash leaves either
  the previous session or the new one. A restart, an `iron dev` reload,
  or a second browser resumes it. A recorded result whose expected value
  or tolerance no longer matches the tag's spec — `range` or `scaling` was
  edited — MUST count as pending, not as verified. `REQ-FLD-008 integration pending`
- A tag MUST be `verified` when every step passed, `failed` when any step
  failed, `skipped` when no step failed and one was skipped, and
  `pending` otherwise. `REQ-FLD-009 unit pending`

## Selective runs

```bash
iron field                           # the checklist and its progress
iron field --tag reactor_01.temperature
iron field --type AI                 # all analog inputs
iron field --object reactor_01       # an area, or an object inside one
iron field --target local            # the single-process site is the only target yet
iron field --dry-run                 # the plan: steps only, no session read, nothing written
iron field --report                  # write the report into the project
```

`iron field` reads the session from `--data-dir`, by default `.iron/` in
the project — where `iron dev` keeps it; give `iron server`'s data
directory to report on a production session. The page's **Write report**
button writes the same report from the running server.

- `--tag`, `--type`, `--object`, and `--target` MUST narrow the checklist,
  the plan, and the report alike: `--tag` to one tag, `--type` to `AI` or
  `DI`, `--object` to the tags whose path is the given path or starts with
  it followed by a dot. `--type AO` and `--type DO` MUST be refused with a
  message that output verification is not built, and a
  `--target` other than `local` MUST be refused, since a project has one
  target until edge targets exist. `REQ-FLD-010 integration pending`

## Commissioning report

Every session generates a Markdown report, committed to Git:

```markdown
# Field Verification Report
Date: 2026-03-24 14:32 · Target: edge_01
Engineer: Arman Seitkali · Authorized by: Aigerim Bekova (operator)

| Tag | Type | Step | Expected | Actual | Result |
|---|---|---|---|---|---|
| reactor_01.temperature | AI | 4mA  | 0.0°C   | 0.1°C   | ✅ |
| reactor_01.temperature | AI | 20mA | 200.0°C | 199.8°C | ✅ |
| pump_01.running        | DI | CLOSE| TRUE    | TRUE    | ✅ |
| pump_01.start_cmd      | DO | ON   | —       | confirmed | ✅ |

47 tags verified · 0 failures · 2 warnings
⚠️ reactor_01.flow — not verified (source unreachable)
⚠️ pump_02.status — skipped by engineer
```

Saved as `reports/field/2026-03-24-edge_01.md`. Author, timestamp, and results
are permanently in version history — the commissioning record survives the
laptop, the engineer, and the integrator.

- The report MUST be written to `reports/field/<date>.md` in the project,
  or `reports/field/<date>-<target>.md` when `--target` is given, with the
  date and time in UTC. It MUST list every step of the selected tags with
  its expected value, actual value, result, and the user who recorded it;
  end with the number of tags in each status and one line per tag that is
  not verified; and say that AO/DO outputs were not verified. The exact form is pinned by the golden file
  `conformance/field-report.md`. `REQ-FLD-011 integration pending`

## Why this matters

Signal checkout is days of every commissioning project, it gates acceptance
payment, and its record-keeping today is Excel + paper + trust. Making it a
repeatable, audited, Git-versioned product workflow is worth more to a working
integrator than any dashboard feature — and no incumbent offers it.
