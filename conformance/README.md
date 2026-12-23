# Conformance Vectors

The executable form of the specs: inputs and the exact outputs an
implementation must produce. Language-neutral YAML, so the same vectors test
the Rust core, a future second implementation, or a plugin author's
assumptions. **Status:** `validate`, `edits`, `mimic-edits`, `io-list`, `dashboards`, `explain`, `mcp`, `packages`, `expressions`, `decode`, `modbus-rtu`, `s7`, `sim`, `publish`,
`polling`, `alarms`, `rules`, `config-hash`, `alarm-journal`, `transport`, and `historian` are run by the test suites of `iron-domain`, `iron-config`, `iron-core`, `iron-historian`, and `iron-server`, `edge` by `iron-edge`, and `notifications` by `iron-notify`;
`commands` has no implementation behind it yet.

| File | What it pins down | Spec |
|---|---|---|
| `validate.yaml` | Project files in → diagnostics out | [tag-model](../docs/specs/tag-model.md), [expressions](../docs/specs/expressions.md), [protocol-drivers](../docs/specs/protocol-drivers.md) |
| `edits.yaml` | Project files + edit operations → exact changed files, or diagnostics and nothing written | [config-lifecycle](../docs/specs/config-lifecycle.md) |
| `mimic-edits.yaml` | Mimic files + edit operations in the editor's request shape → exact changed files, or diagnostics and nothing written | [config-lifecycle](../docs/specs/config-lifecycle.md#edit-operations-on-a-mimic) |
| `dashboards.yaml` | Project files with dashboards → the same project written another way, or every diagnostic with its line | [visual-system](../docs/specs/visual-system.md#custom-dashboards) |
| `io-list.yaml` | An IO-list sheet → tag files, skipped rows, address conversions, assumed types | [device-types](../docs/specs/device-types.md) |
| `explain.yaml` | Project files + one `iron explain` query → the manifest, a context pack, or effective config | [agent-interface](../docs/specs/agent-interface.md) |
| `equipment.yaml` | A project + edits → the changes that can move equipment | [agent-interface](../docs/specs/agent-interface.md) |
| `alarm-changes.yaml` | A project + edits → the alarms that changed, grouped by cause, and which became weaker | [cli](../docs/specs/cli.md) |
| `packages.yaml` | A source text → how it is fetched, or refused; a package's files → what is installed, or the refusal; a project with packages → its diagnostics | [packages](../docs/specs/packages.md) |
| `mcp.yaml` | JSON-RPC lines into `iron agent mcp` → the replies, or none | [agent-interface](../docs/specs/agent-interface.md) |
| `expressions.yaml` | Expression + inputs → value and quality | [expressions](../docs/specs/expressions.md) |
| `decode.yaml` | Registers → values; raw → engineering units | [protocol-drivers](../docs/specs/protocol-drivers.md), [tag-model](../docs/specs/tag-model.md) |
| `mqtt.yaml` | MQTT address text → valid or not; payload → value; availability words; command value → payload | [protocol-drivers](../docs/specs/protocol-drivers.md#mqtt) |
| `modbus-rtu.yaml` | Unit + PDU → frame; what arrives → the answer, or none | [protocol-drivers](../docs/specs/protocol-drivers.md#modbus-rtu) |
| `s7.yaml` | S7 address text → the types it holds, or the correction; bytes ↔ values; points + PDU length → read requests | [protocol-drivers](../docs/specs/protocol-drivers.md#siemens-s7) |
| `sim.yaml` | `sim://` source → accepted or rejected; generator + tag + time → value; value → what the tag type holds; duration text → milliseconds | [protocol-drivers](../docs/specs/protocol-drivers.md#simulator-addressing), [tag-model](../docs/specs/tag-model.md#durations) |
| `polling.yaml` | Points + connection limits → read requests; scan timing → next due time and overruns; driver outcomes → acquisition quality; exception code → outcome and isolation; isolation history → rejoin; literal host → system-tag segment | [protocol-drivers](../docs/specs/protocol-drivers.md#polling), [edge-agent](../docs/specs/edge-agent.md#data-quality) |
| `publish.yaml` | Sample sequence → publish or not | [edge-agent](../docs/specs/edge-agent.md) |
| `alarms.yaml` | Sample sequence → alarm active or not: limits, hysteresis, delays, quality | [alarm-engine](../docs/specs/alarm-engine.md) |
| `alarm-journal.yaml` | Alarm events and operator actions → ISA-18.2 state, journal entries, refusals, annunciation; annunciation times → area flood | [alarm-engine](../docs/specs/alarm-engine.md#the-alarm-journal) |
| `edge.yaml` | Project files + driver outcomes → the edge's samples and alarm events; buffer operations → what is kept, discarded, and covered by a gap marker | [edge-agent](../docs/specs/edge-agent.md) |
| `config-hash.yaml` | Two projects → the same config hash or not | [config-lifecycle](../docs/specs/config-lifecycle.md#config-hash) |
| `commands.yaml` | Command + edge state → accepted or rejected | [command-path](../docs/specs/command-path.md) |
| `rules.yaml` | Rule + inputs over time → active or released, and what it sends | [command-path](../docs/specs/command-path.md#rules-the-automatic-operator) |
| `transport.yaml` | Message pairs → same identity or not; hello version → session version or refusal; tag → owned or not; heartbeat timestamps → clock offset; result state → final or not | [transport](../docs/specs/transport.md) |
| `notifications.yaml` | Text → what is sent in Telegram's HTML mode; text and a budget → shortened text; time → shown time; failures in a row → retry wait | [notifications](../docs/specs/notifications.md) |
| `historian.yaml` | Stored samples and gaps + a query → raw items (value in force, gaps) or bucket aggregates | [historian](../docs/specs/historian.md) |

Rules:

- A case that pins down a numbered requirement cites it (`requirement:
  REQ-…`, from the [requirements index](../docs/requirements.md)); cases
  without one illustrate ordinary behavior. `scripts/requirements.py
  --check` fails on an identifier that does not exist.
- A diagnostic is matched on `severity`, `path`, and `requirement`. Message
  wording is free; codes are assigned by the implementation and then frozen.
  `expect` lists every error; a `validate.yaml` case that also has
  `warnings` lists the paths of every warning.
- Numbers compare with absolute tolerance `1e-6` unless a case sets `tol`.
- A case with no `value` in its expectation asserts only the quality: a
  `BAD` result has no meaningful number.
- A spec change that alters behavior changes these files in the same pull
  request ([operations](../docs/specs/operations.md)).

Whole-site behavior over time is covered by simulation scenarios
(`examples/greenhouse/test/sim/scenarios/`), not here.
