---
status: proposed
type: decision
---

# ADR 0029 — The Configuration Model in Its Own Crate, and the Manifest Derived From It

## Context

`iron-core` held two different things. One was the project's configuration
as the runtime runs it: the YAML subset reader, the typed `Project`, the
validator that builds it, and the diagnostic codes. The other was the
tooling around it: lossless edits, the manifest and `iron explain`, the MCP
operations registry, scaffolding, and the spreadsheet import (`calamine`).
Every runtime crate — `iron-edge`, `iron-server`, `iron-notify`,
`iron-runtime` — depended on `iron-core` for the model, and so linked the
agent interface too; the Command Service would have been next. The crate
graph check counted `iron-core` as shared by both paths, so nothing stopped
a runtime crate from calling an MCP operation.

The configuration was also interpreted twice. The validator built `Project`;
the manifest builder parsed the YAML again and wrote down its own defaults
(`scan_rate` `1s`, `deadband` `0`, alarm `adjustable` `true`). The model had
no `adjustable` at all, and nothing tied the two together: had they
drifted, `iron explain` and the MCP tools would have shown an agent a site
other than the one that runs. The specification requires the manifest to be
derived ([agent-interface.md](../specs/agent-interface.md)), and AGENTS.md
says the same; the code did it by re-reading the sources.

## Decision

1. **A new crate, `iron-config`, holds the project's configuration:** the
   reader of IRON's YAML subset (`yaml`, the only use of `yaml-edit` in the
   workspace), loading a project directory into `Files`, the typed model
   (`model`: `Project`, `Tag`, `Connection`, `Notifications`, …), the
   validator that builds it (`check`, `validate`, `missing_secrets`), and
   the diagnostic codes (`diag`), which stay with the validator that
   assigns them. Codes keep their numbers.
2. **The name is `iron-config`.** It is what is in `config/` and what
   [config-lifecycle.md](../specs/config-lifecycle.md) governs: one
   project's configuration, read, typed, and checked. `iron-model` was
   rejected because `iron-domain` already is the domain model (tag types,
   quality, the alarm state machine); a second "model" crate would invite
   confusion over which one a type belongs in. `iron-domain` stays pure,
   with no dependencies; `iron-config` does I/O (it reads the project
   directory) and depends on `yaml-edit` and `serde`.
3. **`iron-core` is the operations layer on top of it:** edit operations
   (which use `iron-config`'s parser and spans, so there is one reader of
   the subset), the manifest and `explain`, the operations registry and the
   MCP server, scaffolding, the I/O-list import, and `iron test`. It
   re-exports the validator's entry points as operations.
4. **Runtime crates depend on `iron-config`, never on `iron-core`.**
   `scripts/crate-graph.py` checks it: `iron-config` is shared by both
   paths and must not reach a WRITE-path crate; `iron-core` is the agent
   interface, may be reached only from `iron-cli`, and must not itself
   reach a WRITE-path crate. This is the checked boundary: no crate on the
   READ or the WRITE path, nor `iron-runtime`, can call an MCP operation or
   an edit, and the agent interface cannot reach the Command Service.
   `iron-cli` links both into the one binary; the boundary is between
   crates, not processes.
5. **The manifest is a pure function of `Project`** (`manifest::derive`).
   The validator records, for every tag, command, and connection, its
   *declaration*: where it is declared (file, line, column), its fields as
   written, the defaults it took, and any value the model holds in place
   of the written one, each rendered from the same variable the typed
   field is set from. Every default lives in one place — a named constant
   in `iron_config::model` (`DEFAULT_SCAN_RATE_MS`, `DEFAULT_DEADBAND`,
   `DEFAULT_ADJUSTABLE`, `DEFAULT_ON_DELAY_MS`, `DEFAULT_OFF_DELAY_MS`,
   `DEFAULT_ALARM_DEADBAND`, `DEFAULT_PORT`, `DEFAULT_UNIT`,
   `DEFAULT_ORDER`, `DEFAULT_TIMEOUT_MS`, `DEFAULT_RETRIES`,
   `DEFAULT_MAX_BLOCK`, `DEFAULT_MAX_GAP`), applied once by the validator.
   The manifest parses no YAML and holds no default value; it renders the
   effective fields the declaration carries. A declaration is built by
   `Declaration::new`, which refuses (`Misplaced`) a default whose parent
   entry is absent or not a mapping, a default for a field that is
   written, and a replacement for one that is not; the validator reports a
   refusal as a diagnostic, so a value is never dropped silently.
   Inputs, reads, where a derived tag is evaluated, and which tags use a
   connection come from the typed model, through the same functions the
   runtime calls (`Project::derived_evaluated_by`, `Project::areas`).
   Two tests hold it: one compares the manifest with the model for the
   greenhouse example and every valid project in `conformance/`; one, in
   `iron-cli` where both sides are visible, compares it with what the edge
   `Plan` and the server's `TagEngine` are built with — scan rate,
   deadband, alarm limits, delays, and deadband, and connection host,
   port, unit, timeout, and retries.
   Rules that change a value belong to the model, not to a runtime crate:
   a `bool` tag's deadband is `0` (edge-agent.md, `REQ-EDG-019`), so the
   validator stores `0`, a non-zero written one is the warning IRON-W003,
   and the manifest shows `0`; the edge pipeline and the server engine read
   `Tag.deadband` with no rule of their own.
   A derived tag has no scan rate: `Tag.scan_rate_ms` is `None` for it,
   because tag-model.md forbids `scan_rate` on a derived tag and the
   historian's in-force period (historian.md, `REQ-HIS-009`) is twice the
   larger of the heartbeat and the tag's `scan_rate`, so for a derived tag
   it is the heartbeat alone. The manifest shows `scan_rate` only where the
   model holds one.
   Still derived from text, and pending: a command entry's fields, its
   feedback tag (`feedback_for`), and the connection it targets
   (`used_by.commands`) are read from the command's declaration because
   commands have no typed model yet; when the Command Service adds typed
   `Project.commands`, the manifest derives them from it. The tag and
   connection `config` maps are the declaration's rendered fields, not a
   rendering of the typed values; the declarative schema moves them onto
   the typed model. A connection's `concurrency` has no model field yet and
   so no recorded default.
6. **The operations registry takes a context, and an operation's effects
   are one value.** `ops::run` receives a `Context` (today only the scope:
   CLI or the project an MCP server serves), and an `Operation` carries an
   `Effects` value (`writes`, `destructive`, `idempotent`). An operation
   that reaches outside the project, or one that needs an injected
   dependency, adds a field to one of these two types without reshaping
   the registry or its callers.

## Alternatives

- **Keep one crate, split modules.** No dependency boundary: any runtime
  crate could still call the agent interface, and `calamine` would still be
  linked into every runtime crate.
- **A third crate for the YAML subset alone,** used by both `iron-config`
  and `iron-core`. The subset reader has no user besides these two, and
  validation needs its spans; a crate for it is a crate ahead of need.
- **Keep the manifest re-reading the YAML, plus a comparison test.** The
  test catches drift only in the projects it runs on; deriving from
  `Project` removes the second interpretation.
- **Wrap every typed field in a `Field<T>` carrying its span and whether it
  was defaulted.** Structurally strongest, but it rewrites every runtime
  consumer of the model in one change. The declaration beside the typed
  values gives the manifest what it needs now; the declarative field schema
  that follows can move per-field positions into it.

## Trade-offs

- One more crate, and one more line in every runtime crate's manifest.
- `Project` grows by the declarations, which the runtime carries but does
  not read: the fields as written, once per tag, command, and connection.
- The declaration stores a default already rendered as text. Its value is
  taken from the typed field at the moment it is set, so they agree by
  construction, but a later change to the typed field in place (nothing
  does this) would not be reflected; the comparison test covers it.
- Commands have a declaration but no typed model yet; the Command Service
  adds one, its defaults are recorded on the declaration the same way, and
  the manifest's command fields are derived from it.
- Showing every default changes what `iron explain` prints: alarm delays
  and deadband, and every connection field, now appear with their
  defaults, and connection entries carry a `defaults` list. The
  conformance vectors change with it.

## Revisit when

- The declarative per-file field schema lands: names, types, defaults,
  ranges, and descriptions move into it, and the validator, the defaults,
  the manifest, JSON Schema, and the MCP descriptions are driven from it.
- A language server needs per-field positions rather than one per entry.
- Edge and server run as separate processes and the edge binary must not
  link the validator; then loading a validated model could split from
  validating one.
