# Working on iron-concept

This repository holds IRON — an open-source SCADA platform — as an
engineering blueprint (`docs/`) and the implementation growing out of it
(`crates/`). The specs come first: code implements a numbered requirement,
it does not invent behavior. If you are an agent (or a human) editing it,
these are the rules everything else follows.

## The two hard rules

1. **English only.** No Russian (or any other language) anywhere in the repo —
   docs, diagrams, comments. Discussions and issues may be bilingual; files
   may not.
2. **Honest by policy.** Every performance number is either a cited external
   benchmark, a measurement of IRON with its conditions
   ([docs/status.md](docs/status.md#measured)), or explicitly labeled a
   **target**. Committed scope is supervisory SCADA and PLC logic in Structured
   Text, checked and simulated off the hardware
   ([docs/specs/plc-logic.md](docs/specs/plc-logic.md); owner's decision,
   2026-12-22) and never run on a real PLC so far. A PLC runtime of our own is
   exploration and must always be visibly gated as such. If a sentence reads
   as marketing where engineering should be, it is a bug.

## Structure and conventions

- **`docs/specs/` is normative** (MUST/SHOULD, testable). `docs/vision/` and
  `docs/business/` are narrative. `docs/decisions/` holds ADRs — one decision
  per file, with trade-offs; the template is in `docs/decisions/README.md`.
- **One fact lives in exactly one place** — link, don't copy.
- Every file in `docs/{specs,decisions,vision,business,guides}/` carries
  frontmatter: `status:` (`draft`/`proposed`/`accepted`/`superseded`/`exploration`) and
  `type:`.
- **`docs/business/deferred.md` is the parking lot**: ideas kept out of v1,
  each with an explicit return trigger. Never re-add a deferred item to the
  specs without its trigger firing; never delete an idea — defer it.
- **The complexity budget** (`docs/specs/cli.md`): a project containing only
  `config/tags/` is complete; no feature may introduce a new required file.
- Every project in `examples/` must always conform to the current specs — if
  a spec change breaks it, fix both together.

## Naming (do not mix these up)

| Name | Meaning |
|---|---|
| `iron-edge` | the edge agent (Rust, OT side) |
| `iron-server` | the server (Rust: tag engine, historian, Command Service, UI hosting) |
| `iron-domain` | pure shared logic (tags, quality, deadband, ISA-18.2), no I/O |
| `iron-config` | the project's configuration: YAML subset reader, typed model, validator, diagnostic codes — what the runtime runs |
| `iron-core` | the operations library on top of `iron-config` (edits, manifest, explain, generate, MCP registry) that CLI, MCP, and a future LSP wrap |
| package | equipment as text from another Git repository; programs join by an open protocol or the API, there is no plugin API ([extensions.md](docs/specs/extensions.md)) |

## Architecture invariants (never weaken in any edit)

- READ and WRITE are separate paths; nothing but the Command Service writes;
  alarms never act; an LLM is never on the WRITE path.
- No LLM runs inside IRON — the product exposes an agent interface
  (`docs/specs/agent-interface.md`), it never embeds a model.
- Config is text in Git; the manifest is derived, never hand-written. The
  only sanctioned runtime change is a bounded, journaled adjustment
  (`docs/specs/config-lifecycle.md`) — never widen that set in passing.
- One expression language (`docs/specs/expressions.md`). No spec may
  introduce a second mini-language, and no expression context may exist on
  the WRITE path.
- Edge and server talk through one contract (`docs/specs/transport.md`);
  specs describe the contract, never a broker's behavior. Commands are
  at-most-once and never stored.
- No implicit scaling: a value is converted only by an explicit `scaling`.
- Programs change configuration only through the `iron-core` edit
  operations, losslessly; config files stay inside the YAML subset
  (`docs/specs/config-lifecycle.md`). No anchors or merge keys in examples.

## Requirements and conformance

- A normative statement uses the word MUST, and every MUST carries an
  identifier and a test level inline (`REQ-CMD-003 integration`). Assign
  them with `python3 scripts/requirements.py`; never renumber or reuse one.
  `docs/requirements.md` is generated — do not edit it.
- `conformance/` holds the test vectors the implementation is written
  against. A spec change that alters behavior changes the vectors in the
  same commit.
- When code exists: a change that implements a requirement adds a test
  naming its identifier; third-party APIs are checked against the pinned
  version's documentation, not recalled (`docs/specs/operations.md`).

## Code

- A Cargo workspace: `crates/iron-domain` is pure logic with **no runtime
  dependencies** and no I/O; keep it that way. `crates/iron-config` holds
  the project's configuration — loading, the YAML subset reader, the
  schema of its files and fields
  ([ADR 0036](docs/decisions/0036-one-schema-for-config-files.md)), the
  typed `Project`, the validator, and the diagnostic codes — and is the only
  crate that touches the YAML library. `crates/iron-core` is the
  operations layer on top of it (lossless edits, the manifest and explain,
  the MCP operations registry, scaffolding, imports); the manifest is
  derived from the validated `Project`, never from the YAML. Runtime crates
  depend on `iron-config`, never on `iron-core`: `scripts/crate-graph.py`
  lets only `iron-cli` reach the agent interface
  ([ADR 0029](docs/decisions/0029-config-model-crate.md)).
  `crates/iron-cli` is the `iron` binary and contains no logic of its own. `crates/iron-transport` is the transport
  contract's handles and its in-process binding; message types themselves
  are pure and live in `iron-domain`.
  A protocol is `crates/iron-config/src/protocol/<name>.rs` (grammar,
  connection fields, checks) plus `crates/iron-drivers/src/<name>/` (the
  `Driver`), registered in the `protocols!` macro and in `driver::open`
  ([ADR 0050](docs/decisions/0050-industrial-protocols-and-the-driver-seam.md)).
  `crates/iron-drivers` holds the protocol drivers (Modbus TCP and RTU polling, Siemens S7,
  the OPC UA client,
  supervision, connection health, the read-only `probe`); `iron-core`
  reaches the probe only through the `Device` function the CLI injects
  ([ADR 0037](docs/decisions/0037-commissioning-probe.md)).
  `crates/iron-logic` compiles and steps a PLC program on IronPLC, an
  independent MIT project despite the similar name; no other crate names it,
  and only `iron-core` depends on it
  ([ADR 0053](docs/decisions/0053-plc-logic-in-structured-text.md)).
  `crates/iron-historian` is the storage contract, its SQLite engine, and
  the consumer that stores transport data before acknowledging it; the
  pure query semantics live in `iron-domain::history`.
  `crates/iron-sqlite` is the one way a local SQLite store is opened —
  owner-only creation, durability profile, `quick_check`, numbered
  migrations, refusal of a newer schema
  ([ADR 0028](docs/decisions/0028-one-way-to-open-a-store.md)); every
  store opens through it and declares its schema as migrations.
  `crates/iron-server` is the server's READ core (tag engine, intake,
  alarm journal, subscriptions) and the HTTP API, WebSocket, and embedded
  UI ([docs/specs/api.md](docs/specs/api.md)); under `iron dev` it serves
  the mimic editor's endpoints with the edit function `iron-cli` injects
  ([ADR 0045](docs/decisions/0045-mimic-spans-and-the-injected-edit-function.md)).
  It never holds a command
  handle, and `scripts/crate-graph.py` keeps every READ-path crate off the
  WRITE path. `crates/iron-command` is the Command Service — the one WRITE
  path: request checks, the append-only command journal, the lifecycle —
  and the edge's command executor is `iron-edge`'s `executor` module, the
  only holder of the drivers' write handles; only
  `crates/iron-runtime/src/commands.rs` wires them, and a command acts as
  the logged-in user who sent it (ADR 0035).
  `crates/iron-auth` is the site's users, sessions, and read tokens —
  `auth.db`, Argon2id hashes, the password policy, session tokens, the login
  throttle — used by the server's guard and by `iron user` and `iron token`; the pure rules
  (permits, session expiry, throttle waits) are `iron-domain::auth`. It is
  a READ-path crate and holds no handle that writes.
  `crates/iron-runtime` wires the `iron server` role (edge,
  transport, intake, schedules, HTTP, and the notifier when
  `config/notifications.yaml` exists) and is registered there as wiring.
  The browser UI is Svelte in `ui/`; `cargo` never needs Node
  ([ADR 0022](docs/decisions/0022-ui-build-and-embedding.md)).
  `packaging/deb/` holds the systemd unit and the package's maintainer
  scripts, built into a `.deb` by `scripts/package-deb.py`
  ([ADR 0038](docs/decisions/0038-debian-package-and-systemd.md)).
  `crates/iron-notify` is alarm notification behind the journal's hook:
  routing and escalation, the persistent outbound queue, the Telegram
  channel, and the liveness signal; it is a READ-path crate and holds no
  handle that writes.
  `crates/iron-testkit` is test-only: the conformance vectors and repo
  paths, temporary directories, a JSON subset matcher, store schema
  checks, Modbus devices, and a fake Telegram. A helper two test files
  need lives there (or in the crate's `tests/common`), never copied —
  `scripts/duplicates.py` fails on a new repeated 8-line window (`REQ-OPS-019`).
- Diagnostic codes live in `crates/iron-config/src/diag.rs`. A code is
  assigned once and never reused or renumbered. Crates are added when a
  feature needs them, not ahead of it.
- `unsafe` is forbidden workspace-wide. Warnings are errors in CI.
- **No comments in code.** Code is written to be read by a language model;
  names, types, and structure carry the meaning. No `//`, `///`, `//!`,
  `/* */`, or `#` comments and no docstrings — in `crates/`, `Cargo.toml`
  files, and `scripts/`. A reason worth keeping becomes a name, a test, or a
  sentence in a spec or ADR. `scripts/lint-docs.py` enforces this in CI.
  Configuration files and conformance vectors are data, not code: comments
  in them are kept, and edit operations preserve them.
- Tests read the vectors in `conformance/` directly. If a vector and the
  code disagree, decide which is wrong against the spec — never edit a
  vector just to make a test pass.
- A test names the requirement it proves in its name: `req_cfg_007_…`,
  `req_alm_005_to_008_…`, `req_ntf_014_017_…`. A requirement no test names
  is marked in its spec: `REQ-CMD-012 integration pending` (not built) or
  `untested` (built, test owed; only ids already in
  `scripts/untested-baseline.txt`, which only shrinks). Only a real,
  non-ignored test counts; a `ci` requirement is proven by a `test_req_…`
  in `scripts/tests/` that asserts the gate exists. Implementing one means
  naming it in a test and dropping the marker; `scripts/traceability.py`
  fails on either half missing ([ADR 0027](docs/decisions/0027-requirement-traceability-and-one-check.md)).
- An identifier is never removed. A requirement that no longer applies
  keeps its block, rewritten to say what was retired, with the marker
  `REQ-OPS-001 ci retired`; its row stays in the index, it needs no test,
  and `scripts/requirements.py` fails if an id disappears from the index.
- Before using a third-party crate's API, read the pinned version's own
  documentation or source; do not rely on memory of it.

## Before committing

```bash
scripts/check            # every gate CI runs, in order; --fast skips cargo test
```

Diagrams are hand-authored SVG in `docs/assets/`; preview with
`convert -background "#0d1117" -density 110 <file>.svg out.png` (CSS
gradients don't render in ImageMagick previews — check in a browser).
