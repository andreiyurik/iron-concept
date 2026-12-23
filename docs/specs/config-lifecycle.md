---
status: draft
type: spec
depends-on: [tag-model, alarm-engine, cli, deployment]
---

# Configuration Lifecycle

How configuration gets from Git to a running plant, how a plant is tuned
while it runs, and how those changes get back into Git. Rationale:
[ADR 0013](../decisions/0013-bounded-runtime-adjustments.md).

## Three things, three names

| Name | What it is | Where it lives |
|---|---|---|
| **Committed config** | The spec files at a Git commit | Git |
| **Adjustments** | A small, audited set of value changes made on a running site | The site's journal |
| **Effective config** | Committed config with adjustments applied — what actually runs | Derived, on every target |

`effective = committed + adjustments`. With no adjustments the two are
identical, which is the normal state of a site.

## Config hash

- The **config hash** is a hash of the effective configuration in its
  expanded, canonical form (after device-type expansion, with adjustments
  applied). Two targets with the same hash run the same configuration,
  though not necessarily with the same run options.
- The hash MUST be computed from the validated project, never from file
  bytes: comments, blank lines, indentation, flow or block style, the
  order of mapping keys, the quote characters around a string, a default
  written out or left to the model, and which file declares an entry do
  not change it; any change to a value the model holds does. In tags,
  commands, and connections it errs toward a mismatch: a quoted and an
  unquoted scalar differ (a quoted number is text), so do two spellings
  of one value (`40` and `40.0`, `1m` and `60s`), and so does the order
  of a sequence. Cases are in
  [`conformance/config-hash.yaml`](../../conformance/config-hash.yaml). `REQ-CFG-014 unit`
- The hash MUST cover only the configuration that runs: the `config/`
  files the build validates. Simulator scenarios under
  `test/sim/scenarios/`, run options (`--sim`, `--set`), and `evidence`
  are not configuration and do not change it: a `--sim` run, a run with
  `--set`, and a real run of one project carry the same hash. `REQ-CFG-015 unit`
- **Canonical form.** A tree under the keys `tags`, `commands`,
  `connections`, `historian`, and, when `config/notifications.yaml`
  exists, `notifications`. A tag, command, or connection is its effective
  fields: the fields as written plus the defaults the model fills in, less
  `evidence`. The historian (the seven retention periods) and the
  notifications (recipients, policies keyed by priority number, liveness,
  link) come from the typed model with its defaults, every scalar unquoted
  and a duration in its largest whole unit (`90d`, `5m`, `forever`). It is
  encoded with mapping keys in byte order as `{` key value … `}`, a
  sequence as `[` items `]`, a key as `k<n>:<text>`, an unquoted scalar as
  `r<n>:<text>`, and a quoted one as `t<n>:<text>`, where `<n>` is the
  text's length in UTF-8 bytes. The hash is the 64-bit FNV-1a of that
  encoding, written as 16 lowercase hexadecimal digits. It tells
  cooperating targets whether they run the same configuration; it is not a
  cryptographic digest and authenticates nothing.
- Every target records the commit it was deployed from and its current
  config hash. `iron version` and `iron diff` report both ([cli.md](cli.md)).
- The edge sends its config hash when it opens a session, and every command
  carries the hash the server validated it against
  ([transport.md](transport.md), [command-path.md](command-path.md)).

## Applying configuration

Whether triggered by `iron deploy` or by `iron dev` watching files, an apply
follows one sequence:

1. Validate the candidate with the same `iron-config` validator as
   `iron validate`. An invalid candidate is never applied.
2. Swap atomically. A target runs the old configuration or the new one,
   never a mixture.
3. On failure the old configuration keeps running and the failure is
   reported with standard diagnostics.

Under `iron dev` the swap is a restart of the site inside the process, or,
for a change of mimics and dashboards alone, a swap of the served ones in place
([cli.md](cli.md#iron-dev)).

Normative rules:

- An apply MUST NOT lose buffered samples or alarm events. `REQ-CFG-001 integration`
- **Alarm state survives an apply.** An alarm whose definition did not
  change MUST keep its state (active, acknowledged, shelved). A deploy must not
  re-annunciate every standing alarm in the plant. `REQ-CFG-003 integration`
- An alarm whose definition changed MUST keep its state too, and is
  re-evaluated against the new definition with its tag's next value: a
  condition that still holds stays active and is not annunciated again; one
  that no longer holds returns to normal. The decision and its reasons are
  [ADR 0026](../decisions/0026-alarm-state-across-an-apply.md). `REQ-CFG-011 integration`
- An alarm that was removed leaves the alarm list; its history stays in
  the journal. Recording a closing entry for it is not built yet.
- In a multi-host site, edges and the server are applied one target at a
  time and may briefly disagree. The behavior during that window is the
  config-hash mismatch rule in [transport.md](transport.md): reading
  degrades, writing stops, and the window is visible.

## Adjustments

Plants are tuned while they run. An alarm limit that chatters at three in
the morning will be changed by whoever is on site, with or without a
workflow for it. IRON gives that change a narrow, audited path instead of
pretending it will not happen.

### What can be adjusted

An adjustment MUST be limited to exactly these alarm fields, and nothing
else: `REQ-CFG-004 integration pending`

| Field | Why it is adjustable |
|---|---|
| `limit` | Tuning a threshold to the real process |
| `deadband` (alarm hysteresis) | Stopping chatter at the limit |
| `on_delay` / `off_delay` | Filtering transients |

Everything else — sources, types, scaling, ranges, priorities, messages,
suppression conditions, tag deadbands, derived expressions, commands, device
types, dashboards — changes only through Git and a deploy. In particular,
no adjustment can create, remove, or re-target anything, and no adjustment
can touch `config/commands/`.

An alarm MAY opt out with `adjustable: false`; such an alarm changes only
through Git.

### Rules

- Making an adjustment requires the `engineer` role and a free-text reason.
- An adjustment is validated against the effective configuration with the
  same invariants as `iron validate` (limit within `range`, ordering of
  limits). An adjustment that would make the configuration invalid is
  refused.
- Every adjustment is written to the append-only journal before it takes
  effect: who, when, old value, new value, reason.
- An adjustment is not a command: it changes how IRON evaluates an alarm,
  not the state of a machine. It does not pass through the Command Service
  and cannot reach a PLC.
- An adjustment takes effect only when the component that evaluates the
  alarm has applied it. If the owning edge is offline, the adjustment is
  refused — there is no pending state to forget about.
- Adjustments change the config hash.
- Acknowledging and shelving are alarm *state*, not configuration, and are
  unaffected by this section ([alarm-engine.md](alarm-engine.md)); so is a
  rule's manual mode ([command-path.md](command-path.md#rules-the-automatic-operator)).

## Editing configuration

People edit spec files in an editor. Programs edit them through `iron-core`
and in no other way
([ADR 0014](../decisions/0014-config-edits-as-core-operations.md)).

### The file format: a lossless subset of YAML

- Configuration files MUST be UTF-8 YAML restricted to: block mappings and
  sequences, flow mappings and sequences that fit on one line
  (`range: [0, 200]`), plain and quoted scalars, and comments. Anchors,
  aliases, merge keys, explicit tags, block scalars (`|`, `>`), complex keys
  (`? `), directives, multi-document files, multi-line flow collections,
  duplicate keys, and more than 32 levels of nesting are not allowed; `iron validate` MUST
  reject them with a diagnostic. Indentation decides what belongs to what, so
  text that is not well-formed YAML, such as an entry indented deeper than
  the entries beside it, MUST be an error (`IRON-E001`) at the first line
  that is wrong, never read as what it might mean.
  `REQ-CFG-005 integration`
- Reading a file and writing it back with no edit MUST reproduce it
  byte-for-byte. `REQ-CFG-006 integration`

### Edit operations

A closed set, implemented once in `iron-core`:

| Operation | Does |
|---|---|
| `set` | Change the value at an existing path, or add a field to an existing entry |
| `add` | Add a new entry (tag, alarm, instance, command, binding) to a file |
| `remove` | Remove an entry |

- An edit operation MUST leave every byte it did not change untouched —
  comments, ordering, indentation, quoting — and MUST refuse an edit whose
  result would not read back as the value it wrote, or would read any
  entry it does not name differently. `REQ-CFG-007 integration`
- An edit operation MUST validate the resulting project and MUST NOT write a
  result that fails validation; it returns the diagnostics instead. A
  mismatch with the PLC program does not hold the edit back, because the two
  change one after the other, but the answer MUST NOT call the project valid.
  A variable the program does not have yet (`IRON-E152`) MUST be named as
  what is still needed (`still_needed`); any other new error, such as a type
  that no longer agrees with the program's, MUST stand in `diagnostics` as an
  error, also in the question a person answers. A change written with such
  an error has the status `written_with_errors` and exits 1, and its text
  ends by saying that it is written and is not to be repeated; one that only
  leaves something in `still_needed` has the status `ok`. `REQ-CFG-008 integration`
- Edit operations write to a project working tree. They never commit, and
  they MUST NOT run against the configuration of a deployed target: a
  running site changes only by deploy or by adjustment. `REQ-CFG-009 integration pending`
- Every program that changes configuration — `iron diff --pull`,
  `iron generate`, `iron upgrade`, and any future form, binding tool, or
  agent tool — MUST do so through these operations. `REQ-CFG-010 integration`

The operations' callers are CLI commands (`iron edit`, `iron generate`,
`iron diff --pull`, `iron upgrade`) and the MCP `edit` and `generate` tools,
which are the same code.
The visual editor of mimics ([visual-system.md](visual-system.md#layer-3--visual-editor))
runs inside `iron dev` on a workstation and calls the same operations on
mimic files, below. A tag table for tags, alarms, and commands arrives with
the editor's P2 ([vision/editor.md](../vision/editor.md#the-mvp-and-the-phases)),
inside `iron dev`, through the same operations.

### Edit operations on a mimic

The three operations also apply to `config/mimics/<name>.svg`, as byte
splices of the file's text; the file is never re-serialized.

- An element MUST be named by its `id` or, when it has none, by its position:
  child-element indexes from the root, counted in that file's element tree
  (comments and text are not counted); an `id` names one element, as the
  validator holds (`REQ-VIS-028`). The edits of one request apply in
  order, each addressing the document as the previous one left it. `set`
  changes an attribute of the named element or the text of a `text` or
  `tspan` that holds only text; `remove` is given an element address, and removes the element,
  or an element address and an attribute name, and removes the attribute;
  `add` inserts an SVG fragment of exactly one element as a child at an index from 0 to the
  parent's child-element count. `set` on an existing attribute replaces the
  value between its existing quotes, escaping `&`, `<`, and that quote
  character; a new attribute is appended after the last attribute of the
  opening tag, one space before it, in double quotes. `set` of a text
  replaces what lies between the tags, escaping `&`, `<`, and `>`. A removed
  attribute takes the whitespace before it; a removed element alone on its
  line — nothing but space, tab, CR, and LF beside it — takes the line. An added element goes on its own line, with the
  indentation and line ending of the sibling it follows or precedes, when
  that sibling starts its own line, and directly beside it otherwise; text
  or a child put into a self-closing element opens it (`<g/>` becomes
  `<g>…</g>`). There is no further operation. `REQ-CFG-016 integration`
- An `add` MAY instead place its fragment exactly, with `exact`: `skip`,
  a count of the parent's content characters — Unicode scalar values, not
  bytes and not UTF-16 units — after the end of the preceding child element
  (or of the parent's opening tag, at index 0), and `before` and `after`,
  whitespace. The skipped characters may be character data, whitespace,
  and whole comments. The server MUST then insert `before`, the fragment,
  and `after` at that point, and no whitespace of its own; and MUST refuse,
  writing nothing, a `before` or `after` holding anything but space, tab,
  CR, and LF, a `skip` that reaches past the next child element or the
  closing tag, a point inside a comment, a CDATA section, an entity or
  character reference, or other markup, and a parent with no content
  (`<g/>`). The inverse of any
  `remove`, built from the text the remove applied to, is then an exact
  `add` that restores that text byte for byte. `REQ-CFG-020 integration`
- A mimic edit MUST leave every byte it does not name untouched, never
  re-serializing the file, and the project's conformance vectors prove it
  byte for byte. `REQ-CFG-017 integration`
- An edit whose result does not validate as a mimic
  ([visual-system.md](visual-system.md#binding-contract)) — a fragment
  outside the allowlist included — or does not read back as what was
  written, or that writes a character XML 1.0 does not allow (anything but
  tab, LF, CR, U+0020–U+D7FF, U+E000–U+FFFD, and U+10000 on) in an
  attribute value, a text, or a fragment, MUST NOT be written; the
  diagnostics are returned instead. `REQ-CFG-018 integration`
- A mimic MUST be created by an `add` that names a file
  `config/mimics/<name>.svg` that does not exist, with a page size; its
  request states the file's absence as its base, in place of a hash, and is
  refused `stale_file` if the file exists. The server writes the empty
  mimic — an `svg` root with the SVG namespace, a `viewBox` of the page
  size, and a `title` of the name — so the browser serializes nothing. `REQ-CFG-019 integration`

The vectors are `conformance/mimic-edits.yaml`; how a position is found in
the file is [ADR 0045](../decisions/0045-mimic-spans-and-the-injected-edit-function.md).
An attribute value keeps no line break or tab — XML reads them back as
spaces — so such a `set` is refused by `REQ-CFG-018`.

The editor's request, its stale-file refusal, and its dry run are in
[api.md](api.md#the-iron-dev-editor); the same operations reach agents
through the registry ([agent-interface.md](agent-interface.md)).

Files under `packages/` are copies of someone else's text and no edit
operation changes them: [packages.md](packages.md) says how they are replaced
and overridden.

## Evidence: where a fact comes from

A site's facts come from documents: a device manual, the IO list, the
design documentation, a scan. A tag, an alarm, a command, and a connection
may name the document a fact comes from, so that a person — or an agent
that built the entry — can check the claim against its source. The choices
are [ADR 0033](../decisions/0033-evidence-for-configuration-facts.md).

```yaml
air_temperature:
  source: modbus://gh_node_1/holding/0x0000
  type: float32
  evidence:
    document: "GH-NODE register map, rev. 3"
    at: "p. 4, table 2"
    quote: "0x0000-0x0001 air temperature, float32, °C"
```

| Key | Required | Meaning |
|---|---|---|
| `document` | yes | Where a reader finds the document: a path relative to the project root, a URL, or the code it is filed under |
| `at` | no | Where in it, as text: `p. 47`, `sheet 'Pump station', row 112`, `sheet 5, item 3` |
| `quote` | no | The words the fact is read from, at most 200 characters; left out for a scan |

- `iron validate` MUST reject an `evidence` that is not a mapping, that has
  a key other than `document`, `at`, and `quote`, that has no `document`,
  or whose value is empty or not a single scalar, or a `quote` longer than
  200 Unicode characters (IRON-E100). `REQ-CFG-012 unit`
- Evidence MUST NOT change what runs: the model the runtime is built from
  is the same with every `evidence` removed, and `iron validate` never
  opens the document, so one that is not on disk is no diagnostic. `REQ-CFG-013 unit`
- Any language is kept as written, paths with spaces included. How
  `iron explain` shows evidence is in
  [agent-interface.md](agent-interface.md#context-packs).

## Drift, and the way back to Git

`iron diff` compares the committed config at Git HEAD with the effective
config on a target ([cli.md](cli.md)). There are exactly two kinds of
difference:

- **Adjustments** — expected, attributed, and reversible. Reported with
  author, time, and reason.
- **Anything else** — the target does not match any commit plus its
  journaled adjustments. This is unexplained drift and is reported as an
  error.

Adjustments return to Git with one command:

```bash
iron diff --target plant --pull
# writes each adjustment into the spec files in the working tree:
#   config/tags/zone_1.yaml  zone_1.air_temperature.alarms.low.limit  8 → 7
#     adjusted 2026-05-02 03:11 by arman@plant.kz — "chatters at dawn, heater lag"
# review the diff, commit, deploy
```

- `--pull` edits files; it never commits. Review is a human step.
- For a device-type instance, a pulled adjustment becomes an instance-level
  override ([device-types.md](device-types.md)), never an edit to the type.
- When a deploy delivers a commit whose value equals an adjustment, that
  adjustment is retired: the commit is now the source of that value.
- **`iron deploy` MUST refuse** to deploy onto a target holding adjustments
  that the commit being deployed does not contain, and MUST name them. The
  operator either pulls them first or passes `--discard-adjustments`, which
  is itself journaled. A tuning change is never lost silently, in either
  direction. `REQ-CFG-002 integration pending`

## Phasing

The effective-config model and the config hash are part of the first
implementation — they decide what "the running configuration" means.
The adjustment API and its UI arrive with alarm management in Phase 2
([roadmap](../business/roadmap.md)).
