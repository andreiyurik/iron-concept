---
status: draft
type: spec
depends-on: [tag-model, device-types, testing, deployment, config-lifecycle]
---

# The `iron` CLI

Every interaction with IRON goes through a single CLI. No GUI configuration
tools that only run on Windows. No vendor IDEs. This document is the contract
for each command.

Seven verbs you use every day:

```
iron new        scaffold a project from a template
iron dev        run it locally: simulator on, hot reload, dashboard on :4000 — nothing else installed
iron validate   check every spec against its invariants
iron test       run tests (--sim for simulation scenarios)
iron deploy     install the package on a target over SSH (not built yet)
iron field      field verification workflow (commissioning)
iron diff       show drift between Git config and what is running
```

Twelve you reach for less often:

```
iron probe      read an unknown Modbus device: which addresses answer, which byte order (read-only)
iron generate   add a tag · alarm · command · rule · connection, or import an IO list (from-io-list)
iron edit       set · add · remove one entry of the configuration by its dotted path
iron package    install a ready device type with its screen, PLC blocks, and tests: add · update · remove · list
iron review     show which changes can move equipment (uncommitted, or a Git range)
iron explain    answer "where does this go and why" (--effective · --area · --mimic · --topic · --manifest)
iron plc        carry a PLC program to CODESYS or TwinCAT and back (export · import)
iron site       read a running site: values · alarms · history · commands (read-only)
iron console    a live REPL against a running site (READ; WRITE only through the Command Path)
iron server     run the IRON process — what a container or a Pi runs (--role all|edge|server)
iron agent      the agent surface: mcp (serve over stdio) · skill (print the skill file)
iron version    versions across all targets
```

And five for maintaining an installation, specified in
[operations.md](operations.md) and, for `iron token` and `iron user`, in
[security.md](security.md#users):

```
iron backup     save a running site's data in one file
iron restore    bring that data back, here or on a fresh computer
iron upgrade    migrate project files to a newer configuration format
iron token      make, list, and revoke read tokens for programs (host only, never MCP)
iron user       add, list, change, and remove the site's users (host only, never MCP)
```

- `iron help` MUST list every command in one line, grouped by what a person
  is doing; `iron help COMMAND` and `iron COMMAND --help` MUST print the same
  details, for every command. `REQ-CLI-038 integration`

That is the whole surface. `iron` is one binary — CLI, server, simulator, and
MCP server share one core ([ADR 0009](../decisions/0009-rust-for-the-server.md));
the agent interface exposes a deliberate subset of the commands as MCP tools
with the same schema ([agent-interface.md](agent-interface.md)). Commands that were considered
and deliberately left out of v1 — WASM module management, contract diff, split
roles — are in [business/deferred.md](../business/deferred.md) with the
trigger that brings each back.

![The iron workflow: design in simulation, then ship to the plant](../assets/cli-workflow.svg)

## iron new

```bash
iron new myplant && cd myplant
iron dev
# → http://localhost:4000 — live dashboard with simulated data
```

The five-minute path, stated falsifiably:

```
00:00  iron new greenhouse --template greenhouse && cd greenhouse
00:10  iron dev
00:20  open http://localhost:4000
       → 15 tags, live trend chart, one simulated alarm, visible and counted
05:00  a working monitoring system, no PLC, no Docker, no Windows, no license key
```

> **Status: target.** The commands exist and the CI end-to-end test runs
> this sequence on the greenhouse template: `iron new`, `iron dev`, a
> browser that sees live values, an edit applied without a restart, a
> broken file's diagnostic in the overlay, and its fix
> (`ui/e2e/dev.spec.ts`). The test prints the wall time from `iron new` to
> the first live value with the machine it ran on; that is the only
> measurement, and five minutes for a person is still a target.

Templates (`--template blank | greenhouse | pump_station | boiler`) are the
scaffold-level equivalent of device types: a complete, validated, simulated
starting point for a kind of site, not an empty directory. `blank` is the
default: one simulated tag in `config/tags/` and the files
for collaboration below. Each site
template is the configuration and scenarios of its example, byte for byte:
[greenhouse](../../examples/greenhouse/README.md),
[pump_station](../../examples/pump_station/README.md),
[boiler](../../examples/boiler/README.md). `workshop` does not exist yet;
`iron new` refuses it by name.

- Every template, scaffolded, MUST pass `iron validate` with no errors and
  `iron test --sim` with every scenario passing. `REQ-CLI-002 integration`
- Every tag of a template MUST have a value under `iron dev` with no device
  attached: a device tag carries `simulate:`, every other tag is `sim://`
  or derived. `REQ-CLI-011 integration`
- `iron new` MUST NOT write into a directory that exists and is not empty;
  it refuses and writes nothing. `REQ-CLI-003 integration`
- The `blank` template MUST contain only files under `config/tags/` and
  `AGENTS.md`, `.mcp.json`, and `.github/CODEOWNERS`, which nothing requires
  ([agent-interface.md](agent-interface.md#what-iron-new-puts-in-the-project-for-agents)) — the complexity budget below, applied to the scaffold. `REQ-CLI-004 integration`
- `iron new` MUST start a Git repository in the new directory, unless it is
  already inside one or Git cannot be run, and say which of the three
  happened; it commits nothing, because a commit carries a person's name.
  `REQ-CLI-033 integration`
- Configuration written by `iron new` passes through the edit operations
  ([config-lifecycle.md](config-lifecycle.md), REQ-CFG-010): `blank` creates
  its tag with `add`; a template's own files are copied byte-for-byte — the
  identity edit — and the result is validated before anything is written.

Scaffold layout:

```
myplant/
  AGENTS.md          # conventions for any agent (and any new human)
  .mcp.json          # starts `iron agent mcp` in an MCP client (optional)
  .github/CODEOWNERS # who approves changes to commands; inactive until filled in (optional)
  config/
    tags/            # READ specs
    commands/        # WRITE specs (always separate)
    types/           # device types
    dashboards/      # widget layouts
    mimics/          # SVG mnemonics
    connections.yaml # host aliases and protocol parameters (optional)
    deploy.yml       # deploy targets and their areas (used only by iron deploy)
  plc/               # PLC programs in Structured Text (optional; plc-logic.md)
  test/
    sim/scenarios/
```

No `docker-compose.yml` by default: the default deployment is one binary
([deployment.md](deployment.md)). `iron dev --plant` generates one on demand.

**The complexity budget, stated normatively: a project containing only
`config/tags/` is a complete project.** It runs, renders an auto-dashboard
([visual-system.md](visual-system.md)), records history, and raises alarms.
Everything else — commands, device types, custom dashboards, mimics — is an optional layer a site adds when it needs it, and no future
feature may introduce a new *required* file. Complexity grows with the
plant, never greets the newcomer.

## iron dev

The default mode plus the simulator plus hot reload. **Watches `config/`**:
a saved YAML file is validated and, if clean, applied live — the dashboard
updates without a restart; if not clean, the diagnostic appears in the browser
overlay and the running configuration is untouched. This is the development
loop the rest of the CLI exists to feed: edit, see, fix, in seconds. Nothing
in `iron dev` can reach a PLC — the simulator is the only source.

```bash
iron dev [--project DIR] [--port 4000 | --listen 127.0.0.1:4000] [--data-dir DIR] [--set TAG=GENERATOR]... [--log LEVEL]
```

Simulated signals are declared in the specs — a `sim://` source, or a
device tag's `simulate:` generator beside its real `source`
([protocol-drivers.md](protocol-drivers.md#simulating-a-device-tag)) — or
overridden from the command line:

```bash
iron dev                                            # the project's own simulation
iron dev --set reactor_01.temperature=sine:20:180:60s
iron dev --scenario morning_startup                 # not implemented yet: refused
iron dev --plant                                    # not implemented yet: refused
```

Generators: `sine`, `walk`, `step`, and `cycle`, and the process generators
`follow`, `integrate`, and `calc` that read other tags (a tag's `simulate:` only), with the grammar in
[protocol-drivers.md](protocol-drivers.md#simulator-addressing); `--set`
takes the same generator text without `sim://`. The simulator is
the same `iron-edge` code with `sim://` sources — not a toy parallel
implementation.

> **Status:** `iron dev` exists: the site of `iron server --role all --sim`,
> the watcher, and the browser overlay. `--scenario` (playing a timeline
> from `test/sim/scenarios/` live) and `--plant` do not exist yet and are
> refused by name; scenarios run under `iron test --sim`. How a reload
> works, and why the watcher polls, is
> [ADR 0024](../decisions/0024-dev-reload-in-process.md).

- `iron dev` MUST run the site `iron server --role all --sim` runs, with
  the same `--project`, `--listen`, `--port`, `--data-dir`, and `--set`,
  so `REQ-CLI-005` and `REQ-CLI-006` hold for it. Its data directory
  defaults to `.iron/` inside the project, which holds a `.gitignore`
  that ignores the directory. The historian, the alarm journal, and the
  edge buffer all live in the data directory: neither `IRON_DATA_DIR` nor
  `IRON_BUFFER_PATH` is read, so a development run never writes into a
  production data directory. `REQ-CLI-007 integration`
- `iron dev` MUST watch the files a site is configured by (`config/` and
  `test/sim/scenarios/`, not `plc/`) and act once they have stopped changing for one
  poll interval (250 ms), so an editor's burst of writes is one change.
  A change that validates, and whose `--set` overrides still apply, MUST
  be applied without stopping the process. Unless it changes mimics alone
  (below), the site restarts inside it: the listener stays open, every
  WebSocket is closed with code 1012 so its client reconnects and
  resubscribes, and the historian, the alarm journal, and the edge buffer
  carry over as a restart with `REQ-DEP-005` would carry them — nothing
  acknowledged before the reload is lost (`REQ-CFG-001`). A configuration
  that validates but does not start — a failure of the environment, such
  as an unusable data directory — MUST NOT end `iron dev`: the last valid
  configuration is started again on the same listener, the failure is
  published like a refusal below, and the dev status keeps reporting the
  generation that runs. Only when that restart fails too does `iron dev`
  exit, with status 2 and both errors. A change whose
  [config hash](config-lifecycle.md#config-hash) equals the running one,
  such as a comment or a scenario, is not reloaded; the terminal says so.
  `REQ-CLI-008 integration`
- A change whose validated configuration differs from the running one in
  its mimics and dashboards alone MUST be applied in place, without that restart: the
  served mimics, the config hash, and the generation of the dev status
  change together, the mimics first; every WebSocket stays open and
  receives the new dev status; the edge, the transport, the intake, the
  historian, and the alarm journal keep running with their state. "Alone"
  is decided on the validated model, never on file names: a change of
  anything else, with a mimic or without, is applied by the restart. The
  edge's session and the Command Service keep the config hash the site
  started with: neither runs a mimic, they still agree with each other, and
  a command journaled after an in-place apply carries that hash, while the
  dev status reports the new one. Why is
  [ADR 0046](../decisions/0046-a-mimic-change-is-applied-in-place.md). `REQ-CLI-018 integration`
- A change that does not validate, or that `--set` cannot apply to, MUST
  NOT be applied: the site keeps running the last configuration that did,
  and its diagnostics — the format of `iron validate --json`, with code,
  `file:line`, and `hint` — are shown in the terminal and published to the
  browser ([api.md](api.md#iron-dev-status)). Saving files that validate
  again clears them. `REQ-CLI-009 integration`
- When a tag with a device source has no `simulate:` and no `--set`, the
  start MUST say once how many such tags there are, name the first ones, and
  give the command that adds a generator: they show no value until then.
  `REQ-CLI-037 integration`
- The first screen of a project with one area and no dashboard MUST show that
  area's live values under the overview, so that `iron new` and `iron dev`
  end on a moving number. `REQ-CLI-040 integration`
- `--scenario` and `--plant` MUST be refused — exit 2, nothing started —
  with a message that says they are not implemented and what to use
  instead. `REQ-CLI-010 integration`
- A project with errors when `iron dev` starts is refused like
  `iron server`: the diagnostics are printed and the command exits 1.

## iron validate

Reads every spec, checks every invariant, exits non-zero on errors.

```bash
iron validate
# ✅ 47 tags valid
# ⚠️  reactor_01.flow — no alarm limits defined
#     hint: a flow tag without alarms will not detect pump failures
# ❌ pump_02.status — source unreachable (connection refused at 192.168.1.11:502)
# ❌ reactor_01.pressure — alarm high_high (220) exceeds range maximum (200)
#     hint: alarm limits MUST lie inside range — raise range or lower the limit  [IRON-E042]
```

Checks: source URI syntax and protocol addressing
([protocol-drivers.md](protocol-drivers.md)), alarm limit ordering and range
containment, type constraints, expression typing and reference resolution
with no cycles among derived tags ([expressions.md](expressions.md)),
command references, mimic tag and command bindings
([visual-system.md](visual-system.md#layer-2--svg-mimics)), dashboard tag bindings, device-type
expansion, area ownership across edge targets. Reachability problems are
warnings when the target is expected offline (`--offline`). Diagnostic
format: [agent-interface.md](agent-interface.md).

This is the contract that makes AI-generated configuration safe:
nothing reaches the plant floor without passing a deterministic validator.
See [vision/spec-driven.md](../vision/spec-driven.md).

## iron test

```bash
iron test                    # unit + integration for the project
iron test --sim              # every simulation scenario
iron test --sim --object reactor_01
```

Levels and what each proves: [testing.md](testing.md). The scenarios of
installed packages run too ([packages.md](packages.md#commands)).

## iron deploy

Not built yet. It will copy the Debian package to a target over SSH and
install it, so its upgrade, copy of the stores, and rollback are the
package's ([deployment.md](deployment.md#upgrades-and-rollback),
[ADR 0038](../decisions/0038-debian-package-and-systemd.md)). Until then,
copy the `.deb` and `apt install` it. Plant and cloud targets wait for the
plant tier ([deferred.md](../business/deferred.md)).

## iron field

The commissioning workflow — systematic verification of every physical signal,
with results in Git instead of Excel. Full specification:
[field-verification.md](field-verification.md).

```bash
iron probe HOST[:PORT] [--unit-id N] [--holding A-B] [--input A-B] [--coil A-B] [--discrete A-B] \
           [--at TABLE/ADDRESS] [--expect [TAG=]VALUE] [--interval MS] [--write] [--json]
```

`iron probe` is the read-only first look at a device before its tags are
verified ([field-verification.md](field-verification.md#before-the-checklist-iron-probe));
`iron probe --help` explains every argument.

## iron diff

Drift detection — the guarantee that Git is not lying about the plant:

```bash
iron diff --target edge_01
# Comparing git HEAD config ↔ effective config on edge_01 (deployed from 50b1a46)
# ✅ 46 tags identical
# ⚠️  reactor_01.temperature.alarms.high.limit: git=180, running=178
#    adjusted 2026-05-02 03:11 by arman@plant.kz — "trips late on fast ramps"
iron diff --target edge_01 --pull     # write adjustments into the spec files for review
```

- Every deploy records the Git commit and the config hash on the target.
- `iron diff` MUST detect any divergence between the committed spec and the
  effective running config on every target, and MUST distinguish the two
  kinds: journaled **adjustments** (attributed, expected) and unexplained
  drift (an error). `REQ-CLI-001 integration pending`
- `--pull` writes adjustments back into the working tree; it never commits.
- CI SHOULD run `iron diff` against production nightly and alarm on drift.

What an adjustment is, which fields allow one, and why `iron deploy` refuses
to overwrite adjustments it does not contain:
[config-lifecycle.md](config-lifecycle.md).

For an integrator maintaining eleven plants remotely, this single command
replaces "I hope nobody touched it since March".

## iron generate

Adds configuration the way a person would write it, through the edit
operations, so an integrator or an agent adds a primitive in one command.

> **Status:** one entry (below), a device type, an instance, a dashboard, a
> scenario, and `from-io-list` exist. `object --template` is not built.

### One entry: tag, alarm, command, rule, connection

```bash
iron generate connection plc_01 --host 192.168.1.10 --unit 1
iron generate tag site.pressure --source 40012 --connection plc_01 --unit bar --range "[0, 10]"
iron generate alarm site.pressure.high --limit 8 --priority 2 --message "Pressure high"
iron generate command site.pump_speed --target modbus://plc_01/holding/20 --type float32 --limits "[0, 100]" --protection "motor overload relay"
iron generate rule site.pump_speed.pressure_high --when "site.pressure > 8" --value 0
```

The name is `AREA.TAG`, `AREA.TAG.ALARM`, `AREA.COMMAND`,
`AREA.COMMAND.RULE`, or a connection's name; every other argument is a field. `iron generate --help`
lists the fields of each kind and these examples. The vectors are in
[conformance/generate.yaml](../../conformance/generate.yaml).

- The flags of a kind MUST be the text, number, and bool fields the
  configuration schema lists for it
  ([ADR 0036](../decisions/0036-one-schema-for-config-files.md)), as
  `--scan-rate` for `scan_rate`, and the MCP `generate` tool MUST take the
  same fields by name; a field the kind does not have is refused (exit 2),
  and so is a value of the wrong shape, with a hint for that field: a number
  field takes a number, `range` and `limits` two numbers written `[0, 100]`,
  an alarm's `priority` also `P1` to `P4` as the screens write it, a bool field `true` or `false`, and
  a rule's `value` or `release` a number, `true`, or `false`.
  `REQ-CLI-012 integration`
- Every part of the name MUST be one path segment, as a connection alias
  is ([protocol-drivers.md](protocol-drivers.md)), before any file is
  named from it: `a/b` or `../x` is refused (exit 2) with that grammar as
  its hint. `REQ-CLI-017 integration`
- A generator MUST add exactly one entry through the edit operations
  ([config-lifecycle.md](config-lifecycle.md#edit-operations)) where the
  conventions put it — a tag or command into the file that already holds
  its area, else `config/tags/AREA.yaml` or `config/commands/AREA.yaml`;
  an alarm under its tag's `alarms`; a rule under its command's `rules`;
  a connection into
  `config/connections.yaml` — and leave every other byte of the project,
  comments included, as it was. `REQ-CLI-013 integration`
- A generator MUST write nothing, and exit 1 with the diagnostics, when
  the entry already exists, when an alarm's tag or a rule's command does
  not, or when the project would not pass `iron validate` afterwards; a second identical
  run therefore changes nothing. `REQ-CLI-014 integration`
- `--dry-run`, on every generator and on `from-io-list`, MUST write nothing
  and print the change as a unified diff with three lines of context,
  which `patch -p1` applies. `REQ-CLI-015 integration`
- A tag's datasheet `--source` (`40012`) with `--connection HOST` MUST
  become the zero-based `modbus://HOST/holding/11`, and a Modbus tag
  without `--type` MUST get `bool` for a coil or discrete input and
  `float32` otherwise; the answer MUST name both as notes to check. A
  datasheet address without `--connection` is refused (exit 2).
  `REQ-CLI-016 integration`

### A device type and its instances

```bash
iron generate type pump --starter centrifugal_pump
iron generate type big_pump --extends pump
iron generate instance pump_01 --type pump --params "plc: plc_01, base: 0x0100, rated_current: 12.0, rated_pressure: 4.0"
```

The rules above hold for both ([device-types.md](device-types.md)).

- `generate type NAME` MUST write `config/types/NAME.yaml`: a copy of the
  `--starter`, a child of the type `--extends` names, or a
  minimal type to fill in; an existing type is never overwritten.
  `REQ-CLI-019 integration`
- `generate instance NAME` MUST add one line under `instances:` — in the
  file that holds instances of the same type, or a new `config/tags/NAME.yaml`
  when each of those has its own file so named; else where instances of any
  type are, else in `config/tags/instances.yaml` — with `--params` holding the parameters as
  they are written in YAML. An alarm or rule for a tag or command that comes
  from a type MUST be written as that instance's override; when the type
  already has one of that name, it is refused with the `iron edit` command
  that changes it here and the type's file. `REQ-CLI-020 integration`
- An instance that lacks parameters MUST be answered with the complete
  command to run, every missing parameter in it as a placeholder that does
  not validate and explained by its description. `REQ-CLI-034 integration`

Alarm `priority` and `message`, a command's `limits`, and a tag's
`simulate` have no generated default: each is a decision about the plant,
and the validator names the one missing.

### A dashboard

```bash
iron generate dashboard pump_01
```

- `generate dashboard NAME` MUST write `config/dashboards/NAME.yaml` as the
  screen NAME has now — an instance's from its type, an area's a widget per
  tag, any other name a faceplate per area — and never overwrite one. It
  adds no control widget the operator does not already have there.
  `REQ-CLI-028 integration`

### A test scenario

```bash
iron generate scenario pressure_high
```

- `generate scenario NAME` MUST write `test/sim/scenarios/NAME.yaml`, a small
  scenario that passes on the project as it is — an alarm normal, then
  active, or one tag's value where no alarm can be used — and never
  overwrite one. It takes the area NAME mentions, if there is one, and there
  the alarm whose name or direction NAME gives (`hot` is a high limit), and
  the answer MUST say which alarm or tag it checks.
  `iron test --sim` without scenarios MUST name this command.
  `REQ-CLI-036 integration`

### Warnings

- The answer of `iron generate`, `iron edit`, and `iron package` MUST show every error and
  the warnings the change caused, and only count the ones the project had
  before; `iron validate` shows them all. `REQ-CLI-035 integration`

### From an IO list

`from-io-list` turns the project IO list into validated tag specs. Column
mapping is interactive by default — the command guesses from headers and
confirms ("column 'Tag No' → name? [Y/n]"); the `--map "Tag No=name, ..."`
flag exists for CI and scripts, never as the thing a human must learn first.
With `--json` and no `--map`, the command prints the proposed mapping and
writes nothing — the document the MCP `generate` tool returns
([agent-interface.md](agent-interface.md), REQ-AGT-012).
Contract
in [device-types.md](device-types.md).

## iron edit

```bash
iron edit set zone_1.air_temperature.alarms.high.limit 34 --dry-run
iron edit add zone_1.air_temperature.alarms.low "{ limit: 5, priority: 2, message: Cold }"
iron edit remove zone_1.humidity
iron edit --edits '[{"op": "set", "ref": "…", "value": 34}, …]'   # together or not at all
```

A value is written as in the YAML file. What an edit answers and when it
refuses is in [agent-interface.md](agent-interface.md#editing-and-testing);
how it keeps the rest of the file is in
[config-lifecycle.md](config-lifecycle.md). Before `iron edit`, `generate`,
`package`, `plc import`, or `probe --write` writes a change that can move
equipment, it asks the person at the terminal
([agent-interface.md](agent-interface.md#what-only-a-person-decides)).

## iron review

```bash
iron review                                # the files as they are, against the last commit
iron review HEAD~3                         # against that commit
iron review origin/main...HEAD --check     # a branch, in CI
```

- `iron review` MUST list the changes between two versions of the project
  that can move equipment, as defined in
  [agent-interface.md](agent-interface.md#what-only-a-person-decides), and
  warn when a version does not validate. `REQ-CLI-022 integration`
- With `--check` it MUST exit 1 when there is such a change or a version
  does not validate. `REQ-CLI-023 integration`
- `iron review` MUST also list, under `alarms`, every alarm that was added,
  removed, or changed, compared after types, instances, and overrides are
  resolved: its limit, priority, delays, deadband, texts, `suppressed_when`,
  who is notified of it (of the system's own alarms too), and the source,
  unit, range, scaling, deadband, and scan rate of its own tag. Alarms with
  the same changed fields, verdict, and causing files are one group; the text
  shows three sets of values, the largest weakening first, and the count, and
  the JSON holds all. `REQ-CLI-042 integration`
- The verdict MUST be `weaker` for an alarm that is gone, less urgent, raised
  later or further from normal, newly suppressed, told to somebody later or
  not at all, or whose tag is read less often or with a larger deadband;
  otherwise `check` when anything changed that affects when it is raised and
  cannot be judged, such as one `suppressed_when` for another or a unit; and
  `not_weaker` only when every change was judged or is only text. `REQ-CLI-043 integration`
- When a version does not validate, alarms MUST NOT be compared: the answer
  names the version, `earlier` or `later`, and its first error
  (`alarms_not_compared`), and `alarms` is null. `REQ-CLI-044 integration`
- An alarm cannot move equipment
  ([ADR 0052](../decisions/0052-what-an-agent-may-change.md)), so these need
  no acceptance and do not change `--check`. A change in a tag that an
  alarm's derived tag is calculated from, or that its `suppressed_when`
  reads, is not listed.
  Vectors: [conformance/alarm-changes.yaml](../../conformance/alarm-changes.yaml).
- It also lists changed packages ([packages.md](packages.md#a-package-is-untrusted)).
- Outside a Git repository it MUST say so in one line, with what to do, and
  exit 2. `REQ-CLI-039 integration`

## iron plc

```bash
iron plc export                            # ps_plc.xml, for Project > Import PLCopenXML
iron plc import ps_plc.xml --dry-run       # what the engineer changed there, as a diff
iron plc import ps_plc.xml                 # write it into plc/
```

`--connection NAME` picks the program when the project has several. What is
carried, refused, and named is in
[plc-logic.md](plc-logic.md#into-the-engineers-tool-and-back).

## iron explain

One question, one command. The answer is a subgraph of the derived plant
manifest ([agent-interface.md](agent-interface.md)), not prose.

```bash
iron explain reactor_01.temperature
# source      modbus://plc_01/holding/0x1000  scan 1s  deadband 0.5 (type default 0.2 overridden)
# owned by    edge_01 (area reactor_01)
# alarms      high 178 (p2, adjusted from 180) · high_high 195 (p1)
# feeds       reactor_01.delta_t (derived, evaluated on edge_01)
# shown on    dashboard reactor_01
# historian   raw 30d → 1m aggregates 90d
iron explain --effective            # the whole config after device-type expansion
iron explain --area reactor_01      # a compact pack for one area: what an agent or a reviewer needs
iron explain --topic types          # how to write one kind of file
iron explain --manifest > plant.json
```

> **Status:** `iron explain` exists for tags, commands, `--area`, `--mimic`, `--topic`,
> `--effective`, and `--manifest`. A command's answer shows its target,
> who may issue it (role and confirmation), its limits and `max_step`, its
> feedback tag and tolerance, and which defaults were applied; the feedback
> tag's answer names the commands it confirms. The example above also shows
> historian retention and adjustments; none of those is
> built, so the current output lists them as not implemented instead
> ([agent-interface.md](agent-interface.md), REQ-AGT-008).

- `iron explain` MUST answer for a dashboard — its file, widgets, and every
  tag and command it reaches, those of its faceplates and mimics included —
  name on each tag the dashboards that show it, and give `--area` the area's
  screen; the manifest MUST list them under `dashboards`.
  `REQ-CLI-029 integration`

## iron console

A live REPL attached to a running site — the thing developers otherwise
replace with throwaway scripts:

```
iron console --target plant
iron> tags.reactor_01.temperature        # {value: 87.5, quality: GOOD, ts: ...}
iron> alarms.active                      # the ISA-18.2 view, live
iron> history("reactor_01.temperature", last: "1h").describe()
iron> sim.set("reactor_01.temperature", 190)        # only when the target runs the simulator
iron> commands.pump_01.start()           # goes through the Command Path: auth, journal, audit — or is refused
```

The console has no privileged path: reads are reads; a write is a command,
and the command path decides ([command-path.md](command-path.md)).

## iron server

What a container, a Pi, or a systemd unit runs. One binary, three roles:

| Role | Runs |
|---|---|
| `all` (default) | Everything in one process — the single-binary site |
| `edge` | Polling, derived tags, first-level alarms, buffer, command executor, fallback page |
| `server` | Tag engine, historian, alarm management, Command Service, UI, API |

Splitting `server` further into `ui` and `core` for a DMZ is *deferred*
([deferred.md](../business/deferred.md)).

```bash
iron server --role all [--project DIR] [--listen 127.0.0.1:4000 | --port 4000] [--data-dir DIR] \
            [--tls-cert FILE --tls-key FILE] [--sim [--set TAG=GENERATOR]...] [--log LEVEL]
```

> **Status:** `--role all` exists: the edge, the in-process transport, the
> tag engine, the historian, the alarm journal, the API
> ([api.md](api.md)), the auto-dashboard, and — when
> `config/notifications.yaml` exists — the notifier
> ([notifications.md](notifications.md#in-the-server)) in one process, with the
> defaults of [deployment.md](deployment.md#the-single-process-role).
> `edge` and `server` need the NATS binding and are refused by name.
> Every request needs a login of a user made with [`iron user`](#iron-user)
> ([security.md](security.md#authentication-and-authorization)), and a
> listener off loopback serves HTTPS only, with `--tls-cert`/`--tls-key`
> or a self-signed certificate ([security.md](security.md#the-listener-and-tls)).

`--project` defaults to the current directory. The project must validate
with no errors, or the command prints the diagnostics and exits 1 without
starting anything; a listener or data directory it cannot use exits 2.

`--sim` makes the simulator the only source: `sim://` sources, and each
device tag's `simulate` generator
([protocol-drivers.md](protocol-drivers.md#simulating-a-device-tag)). It
also sends every command to the simulator, which stands in for every
device a command targets, and the feedback tag follows the write
([command-path.md](command-path.md#in-simulation)); on loopback a request
without a session acts as `local`, `admin` (`REQ-SEC-019`). Without
`--sim` a command goes to the device, sent by a logged-in user whose role
permits it (`REQ-SEC-020`).
`iron dev` is `--role all --sim` plus the watcher and the diagnostics
overlay. `--port PORT` is short for `--listen 127.0.0.1:PORT`. `--log
LEVEL` sets the process log on stderr
([deployment.md](deployment.md#the-process-log)).

- With `--sim`, the process MUST NOT open a connection to any device. A
  tag whose source is not `sim://`, that has no `simulate` generator, and
  that no `--set` names is not acquired and shows as unknown. Without
  `--sim`, a `sim://` tag is never `GOOD` (`REQ-DRV-087`). `REQ-CLI-005 integration`
- `--set TAG=GENERATOR` MUST replace the tag's source with the generator
  ([protocol-drivers.md](protocol-drivers.md#simulator-addressing)) for this
  run, and the command MUST refuse to start — exit 2, nothing started —
  when it is given without `--sim`, names a tag that has no `source`, or
  gives a generator `iron validate` would reject for that tag
  (`REQ-DRV-013`, `REQ-DRV-014`). The project's files are not changed. `REQ-CLI-006 integration`

## iron backup, iron restore

```bash
iron backup FILE [--data-dir DIR] [--overwrite]
iron restore FILE [--data-dir DIR] [--project DIR]
```

What they promise is in [operations.md](operations.md#backup-and-restore);
how to use them, in [guides/backup.md](../guides/backup.md). Run them on the
site's host, with `sudo` for the installed service. The data directory is
`--data-dir`, else `IRON_DATA_DIR`, else `/var/lib/iron` where the package is
installed, else `.iron` when the current directory is a project, else
`/var/iron`. Restored data belongs to the service's user, else to the owner
of the replaced directory, else to the owner of the folder around it. A file `sudo iron backup` writes belongs to the
person who ran `sudo`. `--project` names the configuration the snapshot is
compared with: by default `/etc/iron/project` for the service, else the
current directory. A refusal exits 2 with the reason and changes nothing.

## iron user

```bash
iron user add NAME --role viewer|operator|engineer|admin [--data-dir DIR] [--password-stdin]
iron user passwd NAME [--data-dir DIR] [--password-stdin]
iron user role NAME ROLE [--data-dir DIR]
iron user remove NAME [--data-dir DIR]
iron user list [--data-dir DIR]
```

Run on the server's host as the service's user; what it may do and how
it reads a password are in [security.md](security.md#users) (`REQ-SEC-008`).
A refusal exits 2 with the reason.

## iron token

```bash
iron token add NAME [--data-dir DIR]     # prints the token, once
iron token revoke NAME [--data-dir DIR]
iron token list [--data-dir DIR]
```

Run where `iron user` is run. What a token may do is in
[security.md](security.md#read-tokens).

## iron site

```bash
iron site values --area zone_1
iron site alarms
iron site history --tag zone_1.air_temperature --last 6h
iron site commands                      # the 50 latest
```

Reads a running site over its API and changes nothing. The address and the
token come from the environment
([agent-interface.md](agent-interface.md#reading-a-running-site)).

## iron agent

```bash
iron agent mcp [DIR]                    # serve the operations as MCP tools over stdio
iron agent skill     # print the conventions the scaffold ships as AGENTS.md
```

Same core, same schemas, same diagnostics as the CLI. There is no MCP tool
for commands, `field`, or `deploy`. Contract and v1 scope:
[agent-interface.md](agent-interface.md).

## Conventions all commands follow

- Exit code 0 = success, 1 = validation/test failure, 2 = environment error.
- When the program reading its output leaves (`iron explain | head`), `iron`
  MUST finish quietly with the exit code it would have had; output that could
  not be written for another reason, such as a full disk, MUST end with exit
  code 2. `REQ-CLI-041 integration`
- `--json` on every read command for scripting and AI consumption.
- Destructive or write-capable operations require explicit flags; nothing
  writes to a PLC without `iron field` authorization or a deployed command
  through the WRITE path.
