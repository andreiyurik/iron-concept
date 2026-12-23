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
> `iron agent mcp` with **ten tools** — `validate`, `explain`, `generate`,
> `edit`, `package`, `test`, `review`, `site`, `plc`, and the read-only device `probe`.
> Everything else on this page is the design those grow into; the
> rows marked *deferred* live in [business/deferred.md](../business/deferred.md)
> with their triggers.

## One core, two interfaces

Every operation exists once, as a function in the `iron-core` library. The
`iron` CLI and the `iron agent mcp` server are thin wrappers over it.

| Operation | CLI | MCP tool | Writes | v1 |
|---|---|---|---|---|
| Validate specs | `iron validate --json` | `validate` | — | ✅ |
| Where does X go and why; effective config; one area; one mimic; the manifest | `iron explain [<ref>] \| --mimic <name> \| --effective \| --area <scope> \| --manifest` | `explain` | — | ✅ |
| Derive artifacts from specs | `iron generate … --json` | `generate` | project files | ✅ |
| Change existing configuration by its dotted path: `set`, `add`, `remove` | `iron edit … --json` | `edit` | project files | ✅ |
| Install, update, or remove a [package](packages.md) of device types | `iron package add\|update\|remove\|list … --json` | `package` | `packages/` | ✅ |
| Simulation scenarios | `iron test --sim --json` | `test` | — | ✅ |
| Which changes can move equipment | `iron review [RANGE] --json` | `review` | — | ✅ |
| Values, alarms, history, and command journal of a running site | `iron site … --json` | `site` | — | ✅ |
| Exchange the PLC program with CODESYS or TwinCAT | `iron plc … --json` | `plc` | the export file; `plc/` | ✅ |
| Read an unknown Modbus device | `iron probe … --json` | `probe` | a tag's `source`, with `write` | ✅ |
| Field verification progress and report | `iron field … --json` | `field` | the report | later |
| Scaffold from a template | `iron new … --json` | `new` | project files | later |
| Git ↔ running drift | `iron diff --json` | `diff` | — | later |

Normative rules:

- **Same result, same shape.** `--json` output and MCP tool results are the
  same JSON document. Exit codes follow [cli.md](cli.md) (0 / 1 / 2); MCP
  returns the same status in the result body.
- **Parity.** The CLI command table and the MCP tool list come from one
  registry in `iron-core`, so an operation cannot drift between interfaces.
  The `REQ-AGT-011` test asserts it for every tool.
- **Read-only by default.** Tools that write do so only inside the project
  directory (`config/`, `test/`, `packages/`, generated files) — never to a PLC, never to
  a running deployment. There is **no MCP tool that submits a command**,
  records a field verification result, or deploys. Those stay
  human-initiated ([command-path.md](command-path.md)). `probe` reads a
  device with read function codes only, inside the caps of
  [field-verification.md](field-verification.md#before-the-checklist-iron-probe),
  and says so in its annotations (`openWorldHint`).
- MCP transport is stdio (`iron agent mcp`) and nothing networked; how a
  cloud agent works is in
  [ADR 0052](../decisions/0052-what-an-agent-may-change.md).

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
- `tools/list` MUST offer exactly `validate`, `explain`, `generate`,
  `edit`, `package`, `test`, `review`, `site`, `plc`, and `probe`, in the registry's order, and a tool's `structuredContent` MUST be the document that the CLI
  command with the same arguments prints with `--json` (the **Parity**
  rule above: both are built from the one registry), except where the size
  limit or the rule for equipment below applies. `REQ-AGT-011 integration`
- An answer longer than 32,000 characters MUST be cut to about that size by
  shortening its largest fields, with `truncated` naming each field, how
  much of it is shown, what to ask instead, and, when nothing was written,
  as `full` the CLI command that prints the whole document. `status`,
  `apply`, `next`, `base`, `written`, `notice`, `from`, and `to` are never
  cut. Of a change left to a person, `equipment` (first its texts over 300
  characters) and `diff` are cut only when the operation has a dry run; `full` is then `apply` with `--dry-run`, which
  shows the person all of it, and `next` says to read that first. `REQ-AGT-022 integration`
- A person approves what they see. Every answer of an operation, in the CLI
  and over MCP, as text and as JSON, MUST show as an escape such as
  `\u{202e}` each control character other than a tab and a line end, a
  carriage return that does not end a line, and each character that is
  invisible or reorders text. In text, a line end inside a value MUST show as
  `\n`, so that no value starts a line of its own; diffs and the YAML of a
  project keep their lines. `apply` MUST quote them so that the command
  shows them and still means the same (`$'…'`, for bash and zsh). `REQ-AGT-025 integration`
- `generate` called with `from-io-list` and without `map` MUST NOT write
  anything; it returns the proposed mapping of the sheet's columns, the
  same proposal the CLI confirms interactively. `REQ-AGT-012 integration`
  `from-io-list` also takes the IO list as `file`, the argument's name
  before `generate` added single entries; `name` is the one it lists.
- A tool MUST read and write only inside the project directory the server
  was started for — a path that leaves it, is absolute, or passes through a
  symbolic link is refused — and MUST write only through the edit
  operations ([config-lifecycle.md](config-lifecycle.md)), plus the import
  report beside them, `package`, which writes `packages/` alone, and the [PLC exchange](plc-logic.md#into-the-engineers-tool-and-back). `REQ-AGT-013 integration`
- An unknown tool is a JSON-RPC error (`-32602`). Arguments the tool
  refuses, and environment failures (exit code 2 in the CLI), are a result
  with `isError: true` and the reason as text, so the agent can correct the
  call. An invalid project or a reference that does not exist (exit code 1)
  is a normal result: its `status` says so.

The exchanges are pinned in
[conformance/mcp.yaml](../../conformance/mcp.yaml).

### Editing and testing

- `edit` MUST change only the entry or field its dotted path names, find the
  file by that path, and answer with the diff, the diagnostics, and what was
  written; `edits` applies several together or none. A result that would not
  validate is refused with its diagnostics and nothing is written
  (REQ-CFG-008). Every new text is first written in full beside its file,
  and a file that cannot be written stops the batch there, with nothing
  changed; only then is each put in place by a rename. `REQ-AGT-016 integration`
  Renames are one per file: a crash or a disk failure between two leaves
  each file whole, some new and some old. `git status` shows which.
- A path to what an instance has from its device type, such as
  `pump_1.current.alarms.high.limit`, MUST be edited as that instance's
  override, and the type left as it is: `set` and `add` write it under
  `instances.`, `remove` takes the entry away from this instance alone. `REQ-AGT-036 unit`
- `edit` answers with `base`, a hash of the files it touches as they were. A
  call that passes a `base` MUST be refused when those files have changed
  since. Every tool that writes also refuses when a file changed between its
  reading and its writing. `REQ-AGT-017 integration`
- `test` MUST run every scenario of the project and stop after 30 seconds,
  reporting as failed each scenario it did not finish. A failure names the
  time, the alarm, the expected and the actual state, and the tag's value. `REQ-AGT-015 unit`

### Reading a running site

- `site` MUST answer with current values, their quality and age; the alarms
  that are active or unacknowledged; one tag's history, newest first; or the
  latest 50 commands of the journal — each in pages, `page.next_offset`
  naming the next. A page MUST hold only as many entries as the size limit
  allows, so following `next_offset` skips none. An argument that does not
  apply to `what` is refused. It sends only `GET` requests. `REQ-AGT-020 integration`
- The address and the credential come from the environment of the process
  and never from an argument, so an agent cannot send the token elsewhere:
  `IRON_SITE_URL` (default `http://127.0.0.1:4000`), `IRON_SITE_TOKEN` or
  `IRON_SITE_TOKEN_FILE`, and `IRON_SITE_CERT`, a PEM file, for a
  self-signed site. The token MUST NOT appear in an answer or an error, MUST
  NOT be sent over plain HTTP to another machine, and MUST NOT follow a
  redirect. When the certificate is trusted but made for other addresses, the
  error names them. `REQ-AGT-023 integration`

The credential is a [read token](security.md#read-tokens): the server
refuses everything but reading, whatever this client does. An agent that can
read the token file can use the token directly, for reading the same things.
A server on loopback under `--sim` or `iron dev` needs no token.

## What only a person decides

A change *can move equipment* when it adds, removes, or alters:

- a command: any field, its rules and schedules included;
- a tag that a rule's condition or a command's feedback reads, directly or
  through derived tags — except its description, unit, alarms, evidence, and
  simulated source, which only inform;
- a connection that such a command or tag uses;
- a PLC program: any `.st` file under `plc/` and its `names.yaml` ([plc-logic.md](plc-logic.md));
- a package that has commands or shared PLC blocks: those blocks and, in its
  types, commands, parameter defaults, and `extends`, used or not
  ([packages.md](packages.md));
- a mimic that has a command button before or after the change: anything
  drawn in it, because a caption moved or a shape hidden changes which
  button an operator believes to press;
- a dashboard that reaches a command before or after the change, by its own
  widget, a faceplate, or a mimic on it: any widget, title, or width of it.
  A type's `dashboard:` counts for every instance that shows it. The
  automatic cards inside a faceplate hold no command and are not compared.

Both versions of the project are compared after validation has resolved
them, not by file path, so a change in `config/tags/` that alters when a
valve opens is found. The vectors are
[conformance/equipment.yaml](../../conformance/equipment.yaml).

- Every such change MUST be found, and listed under `equipment` in the
  answer of every operation that writes, with the file, the fields before
  and after, and the commands it reaches. `REQ-AGT-018 unit`
- The text for a person MUST show a changed or removed entry field by field.
  Of an added one it MUST show every value, and the commands it reaches,
  except what cannot change what is written, how far, how often, or what
  counts as confirmed: a command's `description` and `evidence`, how a
  connection groups its reads, a drawing's hash, and widgets that only show
  values. Those it names, and the JSON holds them. Of a new command that
  requires no confirmation it MUST say that the server accepts an unconfirmed
  request and that a rule may send it if `requires_role` is `operator`; when
  a change takes the confirmation away, it MUST say that a guard is removed.
  A change that leaves `requires_confirm` as it was says neither. Of a
  package it MUST say the same about each command of its types, with the
  value in force after `extends` and the default; where parameters of the
  type decide, `requires_confirm.default` holds what their defaults give,
  computed as for an instance, and a change that lets an instance go without
  the confirmation MUST be told as a guard that is weakened. A value that
  contains `·`, `→`, `⚠`, or `(` MUST stand in quotes, so that no text of a
  project reads as IRON's own. `REQ-AGT-035 unit`
- Over MCP an operation whose change can move equipment MUST NOT write
  anything: it answers `needs_person` with the diff, and `apply`, the CLI
  command by which a person makes exactly that change. No option of the
  server lifts this. `REQ-AGT-019 integration`
- A person's request, or "I approve" in a chat, is not acceptance. A person
  accepts by running that command in their own terminal: before the CLI
  writes such a change, by any operation, it MUST show the change and ask on
  the controlling terminal, never on standard input. Only the number shown
  with the question, a new one each time, typed and ended with Enter, writes
  it, so nothing typed or pasted before the question can accept. Without a terminal it MUST write nothing, answer `needs_person` as over
  MCP, and exit 1. No flag or environment variable skips the question; a dry
  run asks nothing. `REQ-AGT-040 integration`
- Everything the operation has to say about the change (warnings, what a
  package leaves out, the readings of a probe, the rows an import skips) MUST
  come before the question and not again after it. Next to the question MUST
  stand how many changes can move equipment, their names, and the project's
  directory. Every command, connection, program, and package that carries
  a command or a program MUST be named there, before tags and screens, of
  which the rest may be counted. When more than 200 lines stand above the
  question, their number MUST stand there too, with `--dry-run` as the way
  to read them page by page where the operation has it. The change MUST be
  shown whole, however long a line is; only more than 20 whitespace
  characters in a row are folded into a mark with their number, such as
  `[9000 spaces]`. `REQ-AGT-042 integration`
- An accepted answer MUST write exactly the change that was shown: if a file of the
  project changed while the person read, nothing is written. `REQ-AGT-041 integration`

**What this does not protect against.** It stops an agent that uses the MCP
tools or the CLI as they are. An agent that can write files or run a shell
can still edit the YAML, give the CLI a terminal of its own and type the
number, or use the mimic editor of `iron dev`, which writes a
drawing with command buttons without this question because a person draws
in the browser. IRON cannot tell that agent from a person. For it the
boundary is the review: a
protected branch, `iron review … --check` in CI
([cli.md](cli.md#iron-review)), code owners, and a deployment that only a
person starts. Editing `config/` never sends a command.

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
  area contains, cut over MCP by REQ-AGT-022.

### What `iron new` puts in the project for agents

`AGENTS.md` — the loop from `explain` to `review`, what only a person
decides, where things live, how to add and change an entry, and the YAML
dialect. How to write one kind of file is a topic the agent asks for
([ADR 0063](../decisions/0063-topics-an-agent-asks-for.md)):

- `iron explain --topic NAME`, and the MCP tool's `topic`, MUST print one
  topic, also when the project does not validate or load. `REQ-AGT-037 integration`
- `AGENTS.md` MUST list every topic, hold in full what an agent may not do —
  the person gate, no command to a plant, no secret in a file, no invented
  address — and stay under 8 KB. `REQ-AGT-038 unit`
- Every configuration example in `AGENTS.md` and in a topic MUST validate. `REQ-AGT-039 unit`

Beside it, `iron new` MUST write
`.mcp.json`, by which an MCP client that reads the project's own
configuration starts `iron agent mcp` with no manual step, and
`.github/CODEOWNERS`, whose rules are comments until a person names an owner. `REQ-AGT-024 integration`
A project without any of the three is complete. The template
a project was scaffolded from is its reference material: a template is a
complete, validated, simulated site, so the examples are already in
`config/`. `iron agent skill` prints `AGENTS.md` for tools that keep
instructions elsewhere. Nothing in `AGENTS.md` is runtime configuration — it
is documentation that happens to be machine-shaped, versioned with the CLI
that generated it.

## One manifest: intent vs. fact

```
intent   config/**/*.yaml in Git        what the plant should run
         │
         ▼  iron-core: parse → expand device types → resolve refs → graph
manifest machine-readable, derived      tags · alarms · commands · dashboards ·
         (iron explain --manifest)      mimics · targets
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
  deadband, alarms and priorities, which dashboards/mimics show it,
  historian retention; for a dashboard: every bound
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
commands, mimics, `connections.yaml`, `notifications.yaml` — and from
nothing else.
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
- Every mimic entry MUST record its file and title, how many elements it
  has, its text labels, each bound element with its `data-iron-` attributes,
  the tags and commands it shows, and the tags of those tags' areas that it
  does not show; a tag and a command name the mimics (`shown_on`) and
  the `dashboards` that show them.
  `iron explain --mimic NAME` gives one, and `iron explain` without
  arguments gives the areas, connections, mimics, and dashboards by name. `REQ-AGT-021 unit`
- Field values keep the type the schema gives them: numbers and booleans
  only in numeric and boolean fields; every other field — `unit`,
  `description`, `message`, … — is text exactly as written.
- Until edge targets are read from `config/deploy.yml`, the one process owns
  every area ([transport.md](transport.md)), and the manifest names that
  owner `single-process`.
- A part of the manifest whose subsystem is not built —
  historian retention, adjustments, edge
  targets, the command journal — MUST NOT be guessed: the manifest lists it
  under `not_implemented` and carries no data for it. `REQ-AGT-008 integration`
- `iron explain <ref>` answers for a tag or a command path, a device type,
  an instance, or a dashboard: with `--json`, the manifest with only that entry in
  `tags`, `commands`, `types`, `instances`, or `dashboards`. A reference that names none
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
- Third parties may build an assistant as an external tool over this interface ([extensions.md](extensions.md)). IRON does not ship one.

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
and why its tools stay few.
