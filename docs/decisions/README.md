# Architecture Decision Records

Every significant technology or design choice in IRON is recorded as an ADR:
what was decided, why, what was rejected, and what would change our mind.
ADRs are short and final-until-revisited; the living specifications they
support are in [../specs/](../specs/).

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-rust-for-edge.md) | Rust for the edge agent | Accepted |
| [0002](0002-elixir-phoenix-liveview.md) | Elixir / Phoenix LiveView for the server | Superseded by 0009 |
| [0003](0003-nats-jetstream.md) | NATS JetStream as the message bus | Accepted, not built (plant tier) |
| [0004](0004-timescaledb.md) | TimescaleDB as the single database | Accepted, not built (plant tier) |
| [0005](0005-apache-2-license.md) | Apache 2.0 license | Accepted |
| [0006](0006-kamal-for-deployment.md) | Kamal 2 for deployment | Superseded by 0038 |
| [0007](0007-codesys-today-iron-plc-later.md) | Integrate CODESYS today, explore own runtime later | Accepted |
| [0008](0008-extensions-beyond-elixir.md) | Extensions don't require the core language (plugins + WASM modules) | Superseded by 0055 |
| [0009](0009-rust-for-the-server.md) | Rust for the server — one runtime language | Accepted |
| [0010](0010-svelte-for-the-ui.md) | Svelte 5 + TypeScript for the browser UI | Accepted |
| [0011](0011-ai-native-surface.md) | AI-native surface: one core, two interfaces (CLI + MCP) | Accepted |
| [0012](0012-one-expression-language.md) | One small expression language, not a scripting language | Accepted |
| [0013](0013-bounded-runtime-adjustments.md) | Git is the source of truth, with bounded runtime adjustments | Accepted |
| [0014](0014-config-edits-as-core-operations.md) | Configuration edits are core operations on a lossless YAML subset | Accepted |
| [0015](0015-transport-crate-and-capability-handles.md) | Transport messages in iron-domain, bindings in iron-transport, capabilities as handles | Proposed |
| [0016](0016-own-modbus-tcp-client.md) | An own minimal Modbus TCP client, not tokio-modbus | Proposed |
| [0017](0017-edge-agent-structure.md) | The edge agent: a pure pipeline and buffer in an asynchronous shell | Proposed |
| [0018](0018-sqlite-historian.md) | The SQLite historian: rusqlite with bundled SQLite, WAL, IRON-computed rollups | Proposed |
| [0019](0019-alarm-journal-store.md) | The server's READ core as a library, and the alarm journal in its own store | Proposed |
| [0020](0020-persistent-edge-buffer.md) | The persistent edge buffer: a SQLite mirror under the memory buffer, committed once per sync interval | Proposed |
| [0021](0021-http-stack-and-runtime-wiring.md) | axum for HTTP and the WebSocket, in iron-server; the role's wiring in iron-runtime | Proposed |
| [0022](0022-ui-build-and-embedding.md) | The UI: built by Vite in CI, embedded by a build script, never committed | Proposed |
| [0023](0023-notification-delivery.md) | Notification delivery: a blocking ureq client over rustls with bundled roots, and a SQLite outbound queue | Proposed |
| [0024](0024-dev-reload-in-process.md) | `iron dev` reloads by restarting the site inside the process, watched by polling | Proposed; amended by 0046 |
| [0025](0025-simulation-beside-the-source.md) | A tag's development simulation lives beside its source (`simulate:`) | Proposed |
| [0026](0026-alarm-state-across-an-apply.md) | Alarm state across an apply: kept, and re-evaluated against the new definition | Proposed |
| [0027](0027-requirement-traceability-and-one-check.md) | Requirement traceability from test names, and one check command | Proposed |
| [0028](0028-one-way-to-open-a-store.md) | One way to open a local store: iron-sqlite, numbered migrations, and rollback by restoring the copy | Proposed |
| [0029](0029-config-model-crate.md) | The configuration model in its own crate, iron-config, and the manifest derived from it | Proposed |
| [0030](0030-newtypes-for-time-and-names.md) | Newtypes for time and names: `Millis`, `Timestamp`, `TagPath`, `EdgeId`, `Alias`, and named structs instead of tuples | Proposed |
| [0031](0031-the-first-write-path.md) | The first write path: one Command Service, refused outside simulation until authentication exists | Proposed |
| [0032](0032-process-log.md) | The process log: the `log` facade, an own stderr logger, one line per change of state | Proposed |
| [0033](0033-evidence-for-configuration-facts.md) | Evidence: a configuration fact names the document it comes from | Proposed |
| [0034](0034-one-subsystem-contract.md) | One subsystem contract, and a site that stops whole | Proposed |
| [0035](0035-authentication-for-a-farm-site.md) | Authentication for a farm site: local users on the host, cookie sessions, TLS off loopback | Proposed |
| [0036](0036-one-schema-for-config-files.md) | One schema for the configuration files and their fields | Proposed |
| [0037](0037-commissioning-probe.md) | A read-only probe beside the driver, reached by the registry through an injected function | Proposed |
| [0038](0038-debian-package-and-systemd.md) | A Debian package and a systemd unit for a farm site | Proposed |
| [0039](0039-the-automatic-operator.md) | The automatic operator: rules that send declared commands through the Command Service | Proposed |
| [0040](0040-an-untrusted-clock-and-a-full-disk.md) | An untrusted clock is marked; a full disk pauses history, never alarms | Proposed |
| [0041](0041-schedules.md) | Schedules: rules that run on the box's local clock | Proposed |
| [0042](0042-process-simulation.md) | Process simulation: generators that read other tags | Proposed |
| [0043](0043-svg-mimics-are-validated-not-cleaned.md) | SVG mimics are validated, not cleaned | Proposed |
| [0044](0044-a-web-editor-of-edit-operations.md) | A web editor of edit operations, with no canvas engine | Proposed |
| [0045](0045-mimic-spans-and-the-injected-edit-function.md) | Mimic spans from the one reader, and a pure edit function injected into `iron dev` | Proposed |
| [0046](0046-a-mimic-change-is-applied-in-place.md) | A change of mimics alone is applied in place, and the editor applies its own write | Proposed |
| [0047](0047-own-components-on-the-ix-visual-language-with-a-carbon-accent.md) | Own Svelte components on iX's open visual language, with a Carbon accent | Proposed |
| [0048](0048-a-rule-that-fails-raises-an-alarm.md) | A rule that fails raises an alarm; it still does not retry | Proposed |
| [0049](0049-device-types-expand-in-the-configuration-model.md) | Device types expand in the configuration model, and an error points at the line to fix | Proposed |
| [0050](0050-industrial-protocols-and-the-driver-seam.md) | Which industrial protocols, by whose code, and one module per protocol on each side | Proposed |
| [0051](0051-opc-ua-client.md) | OPC UA: the adopted client, trust by fingerprint, one session at a time | Proposed |
| [0052](0052-what-an-agent-may-change.md) | What an agent may change, and what is left to a person | Proposed |
| [0053](0053-plc-logic-in-structured-text.md) | PLC logic in the project, in Structured Text, on IronPLC | Proposed |
| [0054](0054-a-dashboard-is-a-list-of-widgets.md) | A dashboard is a list of widgets with widths in words, and an area is its own faceplate | Proposed |
| [0055](0055-three-doors-and-no-plugin-api.md) | Three doors for other people's work: packages, open protocols, and the interface; no plugin API | Proposed |
| [0056](0056-own-s7-client.md) | Our own S7 client: many addresses per request, a bit written as a bit | Proposed |
| [0057](0057-mqtt-client.md) | MQTT: an adopted codec, our own session, and what a broker does not prove | Proposed |
| [0058](0058-modbus-rtu-on-a-shared-line.md) | Modbus RTU: one line shared by connections, framing apart from the protocol | Proposed |
| [0060](0060-a-package-is-a-vendored-project.md) | A package is an ordinary project, copied into the site's Git | Proposed |
| [0061](0061-the-codesys-exchange.md) | PLC programs go to CODESYS and back as PLCopen XML; Git stays the source | Proposed |
| [0062](0062-bringing-in-an-existing-program.md) | An existing PLC program keeps its own names; what cannot be executed is left out by name or refuses the import | Proposed |
| [0063](0063-topics-an-agent-asks-for.md) | AGENTS.md holds what every task needs, and the rest is a topic an agent asks for | Proposed |
| [0064](0064-the-compiler-runs-inside-limits.md) | The PLC compiler runs inside limits, in IRON's own process | Proposed |
| [0068](0068-a-lost-connection-raises-an-alarm.md) | A lost connection raises an alarm nobody has to configure | Proposed |
| [0069](0069-an-invented-value-is-never-good.md) | On a real server an invented value is never GOOD | Proposed |
| [0070](0070-backup-and-restore.md) | A backup is one tar file of pinned stores, and a restore swaps the whole data directory | Proposed |
| [0071](0071-a-site-derived-from-docs.md) | The site is derived from `docs/`, with Astro and Starlight | Proposed |

## Proposing a decision

1. Open an Issue describing the problem in 3–5 sentences — surface objections
   before writing a thousand words.
2. Copy the template below to `docs/decisions/XXXX-short-title.md`.
3. Open a PR; discussion happens there. Acceptance requires maintainer
   approval and no unresolved blocking objections.

```markdown
---
status: proposed
type: decision
---

# ADR XXXX — Title

## Context        — the problem; why a decision is needed
## Decision       — what we choose, concretely
## Alternatives   — what was rejected and why
## Trade-offs     — what this costs us; if you can't name any, think harder
## Revisit when   — explicit conditions that reopen this decision
```
