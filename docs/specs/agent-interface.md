---
status: draft
type: spec
depends-on: [cli, tag-model, command-path, read-write-separation]
---

# Agent Interface

How AI agents — and scripts, CI, and IDE tooling — interact with IRON. The
rationale is [ADR 0011](../decisions/0011-ai-native-surface.md); the thesis
is [vision/spec-driven.md](../vision/spec-driven.md): agents generate specs,
`iron validate` decides deterministically, humans authorize. This document
is the contract that makes the thesis a product surface.

```
                 ┌──────────────────────────────────────────┐
  human ──CLI──► │  iron-core library API                    │
                 │  validate · explain · generate · test ·   │
  agent ──MCP──► │  diff · new                               │ ──► plant manifest
                 └──────────────────────────────────────────┘       (derived, never hand-written)
                        same code · same result schema · same diagnostics
```

> **v1 scope — deliberately small.** The first release ships exactly this:
> `AGENTS.md` in every scaffold, `--json` on every read command, and
> `iron agent mcp` with **four tools** — `validate`, `explain`, `generate`,
> and the read-only device `probe`.
> Everything else on this page is the design those four grow into; the
> rows marked *deferred* live in [business/deferred.md](../business/deferred.md)
> with their triggers.

## One core, two interfaces

Every operation exists once, as a function in the `iron-core` library. The
`iron` CLI and the `iron agent mcp` server are thin wrappers over it.

| Operation | CLI | MCP tool | Writes | v1 |
|---|---|---|---|---|
| Validate specs | `iron validate --json` | `validate` | — | ✅ |
| Where does X go and why; effective config; one area; the manifest | `iron explain <ref> \| --effective \| --area <scope> \| --manifest` | `explain` | — | ✅ |
| Derive artifacts from specs | `iron generate … --json` | `generate` | project files | ✅ |
| Read an unknown Modbus device | `iron probe … --json` | `probe` | a tag's `source`, with `write` | ✅ |
| Field verification progress and report | `iron field … --json` | `field` | the report | later |
| Scaffold from a template | `iron new … --json` | `new` | project files | later |
| Simulation scenarios | `iron test --sim --json` | `test` | — | later |
| Git ↔ running drift | `iron diff --json` | `diff` | — | later |
| Edit a project file by operation: `set`, `add`, `remove` | `iron edit … --json` | `edit` | project files, never a running deployment | later |

Normative rules:

- **Same result, same shape.** `--json` output and MCP tool results are the
  same JSON document. Exit codes follow [cli.md](cli.md) (0 / 1 / 2); MCP
  returns the same status in the result body.
- **Parity.** The CLI command table and the MCP tool list come from one
  registry in `iron-core`, so an operation cannot drift between interfaces.
  The `REQ-AGT-011` test asserts it for every tool.
- **Read-only by default.** Tools that write do so only inside the project
  directory (`config/`, `test/`, generated files) — never to a PLC, never to
  a running deployment. There is **no MCP tool that submits a command**,
  records a field verification result, or deploys. Those stay
  human-initiated ([command-path.md](command-path.md)). `probe` reads a
  device with read function codes only, inside the caps of
  [field-verification.md](field-verification.md#before-the-checklist-iron-probe),
  and says so in its annotations (`openWorldHint`).
- MCP transport is stdio (`iron agent mcp`) for local agents; anything
  networked is out of scope until a real need appears.

### The v1 MCP server

`iron agent mcp [DIR]` serves the project in `DIR` (default: the current
directory) to one client over stdio. It speaks MCP revision `2026-07-28`
— no handshake, `server/discover`, the protocol version in every request's
`_meta` — and, for a client that opens with `initialize`, the handshake
revisions `2025-11-25`, `2025-06-18`, `2025-03-26`, and `2024-11-05`, as
the [MCP versioning rules](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)
allow a server to do. It is JSON-RPC 2.0 over newline-delimited messages
and nothing else.

- stdout MUST carry only JSON-RPC messages, one per line, none containing a
  newline; anything else the server has to say goes to stderr. `REQ-AGT-010 integration`
- `tools/list` MUST offer exactly `validate`, `explain`, `generate`, and
  `probe`,
  and a tool's `structuredContent` MUST be the document that the CLI
  command with the same arguments prints with `--json` (the **Parity**
  rule above: both are built from the one registry). `REQ-AGT-011 integration`
- `generate` called with `from-io-list` and without `map` MUST NOT write
  anything; it returns the proposed mapping of the sheet's columns, the
  same proposal the CLI confirms interactively. `REQ-AGT-012 integration`
  `from-io-list` also takes the IO list as `file`, the argument's name
  before `generate` added single entries; `name` is the one it lists.
- A tool MUST read and write only inside the project directory the server
  was started for — a path that leaves it, is absolute, or passes through a
  symbolic link is refused — and MUST write only through the edit
  operations ([config-lifecycle.md](config-lifecycle.md)), plus the import
  report beside them. `REQ-AGT-013 integration`
- An unknown tool is a JSON-RPC error (`-32602`). Arguments the tool
  refuses, and environment failures (exit code 2 in the CLI), are a result
  with `isError: true` and the reason as text, so the agent can correct the
  call. An invalid project or a reference that does not exist (exit code 1)
  is a normal result: its `status` says so.

The exchanges are pinned in
[conformance/mcp.yaml](../../conformance/mcp.yaml).

## Diagnostics teach

A diagnostic is the unit of communication between IRON and whoever — or
whatever — is fixing the problem. One format everywhere: CLI, MCP, the
`iron dev` browser overlay.

```json
{
  "code": "IRON-E042",
  "severity": "error",
  "location": { "file": "config/tags/reactor_01.yaml", "path": "reactor_01.pressure.alarms.high_high.limit",
                "line": 23, "col": 13, "end_line": 23, "end_col": 16 },
  "message": "alarm high_high (220) exceeds range maximum (200)",
  "hint": "Either raise range to [0, 250] if the sensor supports it, or lower the limit. Alarm limits MUST lie inside range.",
  "requirement": "REQ-TAG-003",
  "docs": "specs/tag-model.md"
}
```

Normative rules:

- Every diagnostic MUST carry a stable `code`, a `location` precise enough to
  open in an editor — file, YAML path, and a line/column **range**, not just a
  line — a `message` stating what is wrong, and a `hint` stating what to do
  about it. The format is LSP-compatible by design: a future `iron lsp`
  ([deferred.md](../business/deferred.md)) maps it onto editor diagnostics
  without changing it. Agents get MCP; humans get the editor; both wrap the
  same core. `REQ-AGT-001 integration untested`
- Codes are stable across releases; a code is never reused for a different
  condition. `requirement` names the requirement the diagnostic enforces
  ([requirements index](../requirements.md)) and `docs` links to its spec;
  the [conformance vectors](../../conformance/README.md) match diagnostics
  on severity, path, and requirement.
- Diagnostics are written to be pasted, unchanged, into an agent's context as
  the next instruction. Validator output is the fix prompt.
- `iron validate --explain IRON-E042` prints the rule, the rationale, and an
  example — the same text the skill file contains.
- A machine-applicable `fix` field is *deferred*
  ([deferred.md](../business/deferred.md)).

## Context packs

An agent working on `reactor_01` should not read the whole plant. The plant
hierarchy is the agent's context-window boundary.

```bash
iron explain --area reactor_01
# → tags (effective, after device-type expansion)
#   alarms, commands (READ and WRITE specs, clearly separated)
#   dashboards and mimics that reference these tags
#   the device type and parameters, when the area is an instance
#   plugins reading these tags
#   who each alarm notifies, and after how long
#   nothing about line_2
```

Normative rules:

- A context pack is derived from the plant manifest; it is never
  hand-maintained.
- A pack MUST NOT include internals of neighbouring areas. Cross-area
  references appear as names only — the tag or command path, never a
  neighbour's alarm, expression, or field. `REQ-AGT-002 integration`
- Markdown is the default because it is what agents read best and humans
  can read at all; `--json` gives the same pack as JSON.
- A pack MUST omit `evidence` ([config-lifecycle.md](config-lifecycle.md#evidence-where-a-fact-comes-from))
  and give only the number of its entries that cite one
  (`evidence_omitted`); the text of `iron explain <ref>` MUST show the
  entry's evidence and its alarms', one line each, and the other forms
  carry it as written. `REQ-AGT-014 integration`
- A size budget with hierarchical splitting is *deferred* until a real site
  needs it ([deferred.md](../business/deferred.md)); v1 packs are whatever the
  area contains.

### What `iron new` puts in the project for agents

One file: `AGENTS.md` — conventions, the validate rule, where things live, and
the IRON dialects (the YAML schema, Svelte 5 runes for widgets). The template
a project was scaffolded from is its reference material: a template is a
complete, validated, simulated site, so the examples are already in
`config/`. `iron agent skill` prints the same conventions for tools that keep
instructions elsewhere. Nothing in `AGENTS.md` is runtime configuration — it
is documentation that happens to be machine-shaped, versioned with the CLI
that generated it.

## One manifest: intent vs. fact

```
intent   config/**/*.yaml in Git        what the plant should run
         │
         ▼  iron-core: parse → expand device types → resolve refs → graph
manifest machine-readable, derived      tags · alarms · commands · dashboards ·
         (iron explain --manifest)      mimics · plugins · targets
         │
         ├─ iron validate           manifest ↔ invariants
         ├─ iron explain <ref>      manifest ↔ one question
         ├─ iron explain --area     manifest ↔ one area
         ├─ iron generate           manifest → artifacts
         └─ iron diff               manifest ↔ running config on a target   = fact
```

Normative rules:

- The manifest is never hand-written. The only inputs are the spec files.
  Publishing its schema as versioned JSON Schema is *deferred* until an
  external tool reads it ([deferred.md](../business/deferred.md)).
- `validate`, `explain`, `generate`, `diff`, and MCP all read the manifest —
  not the YAML directly — so every tool sees the same effective configuration
  ([device-types.md](device-types.md) expansion happens once).
- `iron explain <ref>` answers, for a tag: source and scan rate, effective
  deadband, alarms and priorities, which dashboards/mimics show it, which
  plugins consume it, historian retention; for a dashboard: every bound
  tag and command; for a command: who may issue it, the feedback tag, the
  timeout, the journal location. With `--json` the output is the manifest
  subgraph; without it, the same facts as compact text, one per line.
- For every tag the manifest records what the configuration implies but
  does not state: the area and the edge that owns it, and — for a derived
  tag — its inputs and whether the edge or the server evaluates it
  ([tag-model.md](tag-model.md)).
- Fact is the *effective* configuration on a target: the commit it was
  deployed from plus any journaled adjustments
  ([config-lifecycle.md](config-lifecycle.md)). `iron diff` compares it to
  the manifest at Git HEAD ([cli.md](cli.md)).

### What v1 derives

The manifest is built from the files the current build reads — tags,
commands, `connections.yaml`, `notifications.yaml` — and from nothing else.
Notification routing appears as recipient names, their channel, the
policy steps, the environment variables the server needs to send them, and
the system tags and alarm that show whether delivery works; chat ids stay
in the file
([notifications.md](notifications.md)), and an area pack says, for each of
its alarms, who is told and when. Normative rules for
what exists now:

- The manifest MUST be a deterministic function of the spec files: the same
  files give byte-identical `iron explain --manifest` output, with no
  timestamps, absolute paths, or anything else from the machine that built
  it. `REQ-AGT-004 integration`
- `iron explain` in every form MUST refuse a project that fails
  `iron validate`: it returns the validator's report, exit code 1, and no
  manifest. There is no manifest of an invalid project. `REQ-AGT-005 integration`
- Every tag entry MUST record its area, its owner, the file and line that
  declare it, every field with the specified defaults applied (`scan_rate`
  `1s` on a sourced tag, `deadband` `0`, alarm `adjustable` `true`,
  `on_delay` and `off_delay` `0s`, and, on a numeric tag, alarm `deadband`
  `0`) and the list of fields that took a default; the values are the ones
  the runtime runs, so a `bool` tag shows `deadband` `0`; the tags its own expressions read
  (derived and alarm suppression); for a derived tag, its inputs and where
  it is evaluated, by the rule in [tag-model.md](tag-model.md) (Derived
  tags), following derived inputs to the measured tags beneath them; and
  the expressions that reference it and the commands that use it as
  feedback. `REQ-AGT-006 integration`
- Every command entry MUST record its area, its owner, the file and line
  that declare it, and its fields as written. A connection entry records
  the file and line that declare it, every field with the defaults applied
  (`host` the alias, `port` `502`, `unit` `1`, `order` `ABCD`, `timeout`
  `1s`, `retries` `1`, `max_block` `125`, `max_gap` `0`) and the list of
  fields that took a default, and the tags and the commands that use it,
  separately. `REQ-AGT-007 integration`
- Field values keep the type the schema gives them: numbers and booleans
  only in numeric and boolean fields; every other field — `unit`,
  `description`, `message`, … — is text exactly as written.
- Until edge targets are read from `config/deploy.yml`, the one process owns
  every area ([transport.md](transport.md)), and the manifest names that
  owner `single-process`.
- A part of the manifest whose subsystem is not built —
  dashboards, mimics, plugins, historian retention, adjustments, edge
  targets, the command journal — MUST NOT be guessed: the manifest lists it
  under `not_implemented` and carries no data for it. `REQ-AGT-008 integration`
- `iron explain <ref>` answers for a tag or a command path, a device type,
  or an instance: with `--json`, the manifest with only that entry in
  `tags`, `commands`, `types`, or `instances`. A reference that names none
  exits 1.
- `iron explain --effective [scope]` prints the effective tags and
  commands — after expansion, with defaults applied — for the whole project,
  one area, or one tag or command. The text form is two parts, each headed by
  a comment line — `# config/tags` and `# config/commands` — and each a valid
  file of that tree.
  For the whole project, written back into an empty one, they MUST pass
  `iron validate` and give every tag and command the same effective fields. `REQ-AGT-009 integration`

The vectors are [conformance/explain.yaml](../../conformance/explain.yaml).

## No LLM in the runtime

- IRON MUST NOT call, embed, bundle, or depend on a language model. Agents run
  in the user's tooling — any IDE, any provider, or none. `REQ-AGT-003 integration untested`
- Model-generated content reaches the plant only through `iron validate`.
  There is no "AI mode" that relaxes a check.
- An LLM is never on the WRITE path. No agent surface submits commands,
  acknowledges alarms, makes adjustments, or authorizes field steps; the Command Service and
  `iron field` have no machine-facing entry point that skips a human.
- Third parties may build an assistant as a plugin or an external tool
  over this interface ([extensions.md](extensions.md)). IRON does not ship one.

## The parity metric (deferred to the end of Phase 1)

Per release, two numbers, published in the repo:

| Task | Actor | Allowed inputs | Measured |
|---|---|---|---|
| Add a plant area (tags, alarms, one dashboard) that passes `iron validate` and `iron test --sim` | an agent | MCP + `AGENTS.md` + `iron explain --area` | attempts, wall time, diagnostics hit |
| Same task | a new engineer | quickstart + docs | wall time, questions asked |

> **Status: target.** The metric is defined so that the AI-readiness claim is
> falsifiable. No measurement exists yet; the first one is the entry
> criterion for Phase 2 ([roadmap](../business/roadmap.md),
> [deferred.md](../business/deferred.md)).

If agents fail despite context packs and the skill file, the diagnosis is
"too many concepts", and the fix is fewer conventions — not better prompts.

## Bootstrap loop

IRON's own development uses this surface: contributors are expected to work
with agents pointed at `AGENTS.md` and the MCP server of the current build.
A missing or wrong diagnostic is found by the people writing IRON before any
integrator sees it. This is why `iron agent mcp` ships in Phase 1, not last —
and why it ships with four tools, not ten.
