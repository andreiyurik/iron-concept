---
status: proposed
type: decision
---

# ADR 0029 — The Configuration Model in Its Own Crate, and the Manifest Derived From It

## Context

`iron-core` held both the configuration as the runtime runs it (the YAML
subset reader, the typed `Project`, the validator, the diagnostic codes)
and the tooling around it (lossless edits, the manifest and `iron explain`,
the MCP registry, scaffolding, the `calamine` import). Every runtime crate
depended on `iron-core` for the model and so linked the agent interface;
the crate-graph check counted it as shared, so nothing stopped a runtime
crate from calling an MCP operation.

The configuration was also interpreted twice: the manifest builder parsed
the YAML again with its own defaults (`scan_rate` `1s`, `deadband` `0`,
alarm `adjustable` `true`, which the model did not even have). Had they
drifted, `iron explain` and the MCP tools would have shown an agent a site
other than the one that runs, against the derived-manifest rule of
[agent-interface.md](../specs/agent-interface.md).

## Decision

1. **`iron-config` holds the project's configuration:** the YAML subset
   reader (the only use of `yaml-edit`), loading a directory into `Files`,
   the typed model, the validator (`check`, `validate`, `missing_secrets`),
   and the diagnostic codes, which keep their numbers.
2. **The name is `iron-config`** — what is in `config/` and what
   [config-lifecycle.md](../specs/config-lifecycle.md) governs.
   `iron-model` would blur with `iron-domain`, which stays pure;
   `iron-config` does I/O and depends on `yaml-edit` and `serde`.
3. **`iron-core` is the operations layer on top:** edits (through
   `iron-config`'s parser and spans, so there is one reader), manifest and
   `explain`, the registry and MCP server, scaffolding, the I/O-list
   import, and `iron test`; it re-exports the validator as operations.
4. **Runtime crates depend on `iron-config`, never on `iron-core`.**
   `scripts/crate-graph.py` checks it: `iron-config` is shared and reaches
   no WRITE-path crate; `iron-core` is reached only from `iron-cli` and
   reaches no WRITE-path crate. The boundary is between crates, not processes.
5. **The manifest is a pure function of `Project`** (`manifest::derive`).
   It parses no YAML and holds no default. The validator records, per tag,
   command, and connection, a *declaration*: where it is declared, its
   fields as written, the defaults it took, and any value the model holds
   in place of the written one, each rendered from the variable the typed
   field is set from. Every default is one named constant in
   `iron_config::model` (`DEFAULT_SCAN_RATE` … `DEFAULT_MAX_GAP`), applied
   once. `Declaration::new` refuses (`Misplaced`) a default without a
   mapping parent, a default for a written field, and a replacement for an
   unwritten one; the validator reports it, so nothing is dropped silently.
   Inputs, reads, and evaluation side come from the functions the runtime
   calls (`Project::derived_evaluated_by`, `Project::areas`). Two tests
   hold it: the manifest against the model for the greenhouse and every
   valid vector project, and, in `iron-cli`, against what the edge `Plan`
   and the server `TagEngine` are built with.
   A rule that changes a value belongs to the model: a `bool` tag's
   deadband is stored as `0` (`REQ-EDG-019`, a non-zero one is IRON-W003),
   and a derived tag's `scan_rate` is `None` (its in-force period is the
   heartbeat alone, `REQ-HIS-009`).
   Pending: a command's fields, its feedback tag, and its connection are
   read from its declaration until commands have a typed model; tag and
   connection `config` maps are the rendered declaration until the
   declarative schema; `concurrency` has no model field and no default.
6. **The registry takes a `Context`, and an operation's effects are one
   `Effects` value** (`writes`, `destructive`, `idempotent`), so a new
   scope or dependency adds a field, not a new registry shape.

## Alternatives

- **One crate, split modules** — no dependency boundary, and `calamine` in every runtime crate.
- **A third crate for the YAML subset** — no user besides these two; a crate ahead of need.
- **Re-read the YAML plus a comparison test** — catches drift only on the projects it runs.
- **`Field<T>` with span and default flag** — rewrites every runtime consumer at once.

## Trade-offs

- One more crate; `Project` carries declarations the runtime never reads.
- A declaration's default is text taken from the typed field as it is set;
  a later in-place change to the field would not show (nothing does this;
  the comparison test covers it).
- `iron explain` now shows every default — alarm delays and deadband,
  every connection field, a `defaults` list per connection — and the
  conformance vectors changed with it.

## Revisit when

- The declarative per-file field schema lands and drives the validator,
  defaults, manifest, JSON Schema, and MCP descriptions.
- A language server needs per-field positions.
- Edge and server run as separate processes and the edge binary must not
  link the validator.
