---
status: draft
type: business
---

# Deferred, Not Dropped

Ideas that are part of IRON's design but **not part of the first
implementation**. Each one was argued for, some were specified in detail, and
all were moved here for the same reason: the first release must be small
enough to ship and to learn from. Rails was extracted from Basecamp, not
designed ahead of it; IRON's v1 is the greenhouse and the pump station, and
the framework is what survives contact with them.

Each entry names the **trigger** that brings it back. Nothing here returns
because it is elegant; it returns because someone needed it.

| Idea | What it is | Why not in v1 | Trigger to revisit | Where detailed |
|---|---|---|---|---|
| **Supervisory automation** | Rules and schedules that issue commands ("open the vent above 30°C", "close the valve at 2am"), declared in `config/commands/` and run through the full Command Path with a service identity | Returned for condition rules: IRON's target user — a small farm with no PLC logic of its own — fired the trigger ([ADR 0039](../decisions/0039-the-automatic-operator.md)). Returned for schedules too: the same farm's lights and irrigation run by the clock, which no tag holds ([ADR 0041](../decisions/0041-schedules.md)) | A real Level 1 site with no controller that would otherwise choose Home Assistant or Node-RED over IRON for this reason alone — and never as a side effect of alarms (fired for rules); fired for schedules | [specs/command-path.md](../specs/command-path.md#rules-the-automatic-operator), [guides/hardware.md](../guides/hardware.md) |
| **Richer schedules** | A schedule combined with a tag condition ("irrigate 06:00–07:00 if the soil is dry"), times relative to sunrise or sunset, holiday calendars, and a site time zone declared in config instead of the box's | A window, an `at`, and `days` cover the lights and the valve; each of these adds semantics (quality of the condition, location, a calendar format) no site has asked for | A site whose schedule cannot be written as a window or an `at` on its days, or whose server runs in a zone other than the site's | [ADR 0041](../decisions/0041-schedules.md) |
| **Stateful expression functions** | Rate of change, moving average, totalizer, timers, previous value in the expression language | Need memory across evaluations and defined behavior across restarts and gaps; a separate program covers them meanwhile | The same stateful calculation written as a program at two different sites | [specs/expressions.md](../specs/expressions.md), [ADR 0012](../decisions/0012-one-expression-language.md) |
| **Command permissives** (`permitted_when`) | A boolean expression on a command that must hold for the Command Service to accept it, shown to the operator as the reason a button is disabled | Real interlocks belong in the PLC; a server-side copy can disagree with it, and it would put an expression context on the WRITE path | Operators at a real site repeatedly issue commands the PLC then refuses, and want to see why before clicking | [specs/command-path.md](../specs/command-path.md) |
| **Direct edge-to-server binding** | A third transport binding: an edge connects straight to the server over one authenticated stream, no broker | Two bindings already double the transport test matrix; NATS is one small binary | A site with one or two remote edges for which operating a broker is the stated obstacle | [specs/transport.md](../specs/transport.md), [ADR 0003](../decisions/0003-nats-jetstream.md) |
| **Sparkplug B** | The industrial convention on top of MQTT: typed metrics, birth and death certificates, sequence numbers | The devices small sites buy publish plain topics or JSON, which the MQTT driver reads | The first site whose gateway or PLC speaks Sparkplug B only | [specs/protocol-drivers.md](../specs/protocol-drivers.md#mqtt), [ADR 0057](../decisions/0057-mqtt-client.md) |
| **Automatic server failover** | Two or more servers with automatic promotion: database quorum (three voters), a single active Command Service, alarm state and command journal that move with it | Needs its own spec; a standby switched over by a person covers sites that tolerate minutes of supervisory downtime, which is most of them | First site whose requirement is supervisory availability without a person in the loop | [specs/deployment.md](../specs/deployment.md) |
| **WASM modules** (edge + server) | Sandboxed, language-agnostic in-process modules: stateful calculations, alarm enrichment, notification channels | Two host interfaces to design and keep stable for zero users; expressions, a separate program on an open protocol, and the HTTP API cover every known need today | First extension that neither an expression nor a separate program can do (latency-critical stateful calculation, or must run on the edge without a network) | [specs/extensions.md](../specs/extensions.md), [ADR 0055](../decisions/0055-three-doors-and-no-plugin-api.md) |
| **A port that accepts values over HTTP** | A program without a broker posts samples for the tags its token names | A new way for wrong values to enter; MQTT, OPC UA, and Modbus already carry them | A real program that no supported protocol suits | [ADR 0055](../decisions/0055-three-doors-and-no-plugin-api.md) |
| **`iron module` command** | Vendored install/list/remove of WASM modules | No WASM in v1 | Arrives with WASM modules | [ADR 0055](../decisions/0055-three-doors-and-no-plugin-api.md) |
| **A test harness and trust levels for outside drivers** | `iron test --driver` runs a driver program against a protocol simulator, injects faults, and gives it a visible level | No outside driver exists to test; quality and the range of a tag are checked for every source | Two outside driver programs, or a site that asks which to trust | [ADR 0055](../decisions/0055-three-doors-and-no-plugin-api.md) |
| **`iron contract diff`** | Semver + breaking-change detection across the extension contracts and REST/WS API | Conformance vectors and tests hold the contracts; a changelog names the changes | The first community package or tool breaks on an upgrade | [specs/extensions.md](../specs/extensions.md) |
| **Plant tier** | Several hosts: remote edges in the OT zone and a LAN server joined by NATS JetStream, history in TimescaleDB, deployed by Kamal 2 or the package over SSH; in-place history migration from a single-host site; `iron dev --plant` running that topology locally on Compose | A farm runs on one host; a broker, a database server, and containers are three services to operate for a site that needs none of them | The first site that one host cannot serve: an edge that must sit in another network zone, or more tags than one host keeps up with | [specs/deployment.md](../specs/deployment.md#plant-and-cloud-tiers-not-built), [ADR 0003](../decisions/0003-nats-jetstream.md), [ADR 0004](../decisions/0004-timescaledb.md), [ADR 0006](../decisions/0006-kamal-for-deployment.md) |
| **Cloud instance** | A VPS serving dashboards of one or more sites, read-only, from the plant tier's broker and database, with automatic TLS | Needs the plant tier, and a farm's dashboards are on its LAN | A user who must see a site from outside its network and cannot use a VPN | [specs/deployment.md](../specs/deployment.md#plant-and-cloud-tiers-not-built) |
| **Split-role deployment** (`iron server --role ui` / `--role core`) | Same binary on two hosts: UI role in a DMZ with no command credentials; Command Service in the protected zone | Implied by existing decisions and cheap later; no v1 site has a DMZ | First plant with an IEC 62443-style DMZ or internet-reachable dashboards | [specs/security.md](../specs/security.md) (contour rule), this page (mode details below) |
| **Single sign-on** (SAML 2.0, OIDC, LDAP) | Users and passwords from the organization's directory instead of `auth.db` | A farm has no directory; each protocol is a dependency and a failure mode at login, the moment an operator needs in | First site that must use its existing directory accounts, by policy, for SCADA access | [specs/security.md](../specs/security.md#authentication-and-authorization), [ADR 0035](../decisions/0035-authentication-for-a-farm-site.md) |
| **Per-object roles** | A role per area or object ("operates Line 1, views Line 2") instead of one role per user for the site | A farm's few people see and run everything; scoped grants need a grant model, its UI, and its audit | A site where one person must be able to command one area and not another | [specs/security.md](../specs/security.md#roles) |
| **Second factor** (TOTP, WebAuthn) | A second factor at login, or for administrative operations — never on emergency or protective commands (`REQ-CMD-003`) | Users are managed on the host, so there is no administrative operation over HTTP to protect; a lost phone must not lock a farmer out | A site whose policy or insurer requires MFA, or the first administrative operation served over HTTP | [specs/command-path.md](../specs/command-path.md#authentication-strength-vs-urgency) |
| **API tokens beyond reading** | Tokens that expire, are limited to an area, or may do more than read | Returned in part: read-only tokens are built (owner decision, 2026-12-22). An expiry or a scope adds a setting to get wrong, and a program that acts on the plant needs its own review | A site whose policy requires expiry, or an integration that must not see the whole site | [specs/security.md](../specs/security.md#read-tokens) |
| **User management in the web UI** | Add, remove, and change users from the browser as an admin | `iron user` on the host needs no password-changing endpoint, no bootstrap page, and no admin session to protect | A site whose admin has no shell on the host | [specs/security.md](../specs/security.md#users) |
| **One element bound to a tag's value and its quality** | `data-iron-tag` plus `data-iron-quality` on the same element, so one shape shows the value and names a bad quality | Two elements (a value and a quality text) already express it; which attribute wins on a shared element is a semantic decision nobody needs yet | An integrator needs one element to do both and two elements do not fit the drawing | [specs/visual-system.md](../specs/visual-system.md) |
| **A desktop shell for the editor** (Tauri) | The visual editor packaged as an installable application with native file dialogs and offline use, instead of a browser pointed at `iron dev` | `iron dev` already serves a browser; a shell adds installers, signing, and a WebKitGTK surface (not measured) for no present need ([ADR 0044](../decisions/0044-a-web-editor-of-edit-operations.md)) | An engineer who must edit on a machine that cannot run `iron dev`, or a site policy that forbids a browser against it | [vision/editor.md](../vision/editor.md) |
| **Collaborative simultaneous editing** | Two people editing one mimic at once, with live cursors or merged gestures | Git merges the files and a stale edit is refused ([api.md](../specs/api.md#the-iron-dev-editor)); a mimic has one author in practice | Two engineers repeatedly losing edits to the stale-file refusal on one mimic | [specs/visual-system.md](../specs/visual-system.md#trade-offs-accepted) |
| **Browser system tests** (Playwright) | End-to-end "frame became a pixel" tests in CI | Slow and brittle; Vitest on widgets + the integration chain test + `iron test --sim` cover behavior | A class of UI regressions that the unit layer demonstrably misses | [specs/testing.md](../specs/testing.md) |
| **Context-pack size budget & splitting** | `iron explain --area` enforcing a token budget and splitting by hierarchy | v1 areas are small; the rule matters at refinery scale | First site where one area's pack exceeds what an agent can use; until then an MCP answer over the limit is cut and says so (REQ-AGT-022) | [specs/agent-interface.md](../specs/agent-interface.md) |
| **Published manifest JSON Schema** | Versioned schema for the derived plant manifest | Schema stabilizes by being used; publishing v0 invites dependence on it | First external tool (not IRON's own) reading the manifest | [specs/agent-interface.md](../specs/agent-interface.md) |
| **CLI ↔ MCP parity enforced by a CI test** | Registry-generated command table + tool list, asserted equal | Returned: the fourth tool, `probe`, fired the trigger; the `REQ-AGT-011` test asserts parity for every tool | Fourth MCP tool (fired) | [specs/agent-interface.md](../specs/agent-interface.md) |
| **AI-parity metric** (agent vs. new engineer) | Per-release measurement of "add a plant area" by an agent with MCP+skill vs. a human with the quickstart | Needs a stable quickstart and a stable MCP first | End of Phase 1 — the first measurement is the Phase 2 entry criterion | [specs/agent-interface.md](../specs/agent-interface.md) |
| **Machine-applicable `fix` in diagnostics** | A diagnostic carries a patch an agent can apply verbatim | `hint` text is enough for agents today; `fix` needs a patch format | Evidence that agents misapply hints in a pattern a patch would prevent | [specs/agent-interface.md](../specs/agent-interface.md) |
| **Runtime-loadable custom widgets** | A Svelte widget written outside IRON, loaded into the embedded UI without rebuilding the binary | The UI is compiled into the binary; loading foreign components at runtime needs a shared Svelte runtime or an `iron build` step with a Node toolchain — both real work. Today a custom widget is a PR to the built-in library, and SVG mimics cover "my own picture" | An integrator needs a widget the library lacks and cannot wait for a release | [specs/visual-system.md](../specs/visual-system.md) |
| **Supported-devices page** | A generated, searchable list of every PLC / sensor / protocol that a driver has been run against — the discovery engine Home Assistant's integrations page is | Needs more than one driver to list | Three kinds of real device reported working | [specs/extensions.md](../specs/extensions.md) |
| **Package index** | An index of community packages (vendoring stays the install mechanism) | Vendoring + Git is enough until there is something to index; [packages](../specs/packages.md) install that way without an index (owner decision, 2026-12-22) | Ten published packages | [specs/extensions.md](../specs/extensions.md) |
| **Spec-file JSON Schemas in the scaffold** | `iron new` ships JSON Schemas for tags/commands/dashboards (generated from the same Rust types as the WS protocol) + a `yaml-language-server` association line — autocomplete, inline validation, and hover docs in any editor with zero extension code | Schemas are generated from types that do not exist yet | The Phase 1 types stabilize — this is the first deferred item expected to return, possibly within v1 | [specs/agent-interface.md](../specs/agent-interface.md) |
| **`iron lsp`** | A thin LSP server over the same core as the CLI and MCP: validator diagnostics inline in YAML, hover = `iron explain`, go-to-definition and rename across tag references. Agents get MCP, humans get LSP — the third thin facade | `iron dev`'s browser overlay already closes the edit-see-fix loop for v1; the diagnostic format is already LSP-compatible, so waiting costs nothing | First integrator routinely editing specs outside `iron dev` | [specs/agent-interface.md](../specs/agent-interface.md) |
| **VS Code extension** (mimic preview, simulator panel) | What LSP cannot do: live SVG mimic preview with binding overlay, dashboard preview, a simulator control panel in the editor | Editor-specific UI for zero users; the LSP tier must exist and prove demand first | A real user living in VS Code asks for more than `iron lsp` gives | [specs/visual-system.md](../specs/visual-system.md) |
| **Immutable firmware images for edge** | Yocto/Buildroot + A/B OTA (RAUC/Mender-style) as an alternative to the Debian package on edge devices | The package and a static binary cover Phase 1–2 hardware | First harsh-environment deployment where container updates are the wrong tool | [specs/deployment.md](../specs/deployment.md), [guides/hardware.md](../guides/hardware.md) |
| **PLC runtime** | An open IEC 61131-3 runtime shipped by IRON. PLC logic itself left this list by the owner's decision of 2026-12-22 ([specs/plc-logic.md](../specs/plc-logic.md)) | Long-term exploration, gated separately; open runtimes already exist to build on | Per [specs/plc-runtime.md](../specs/plc-runtime.md) and [ADR 0007](../decisions/0007-codesys-today-iron-plc-later.md) | [specs/plc-runtime.md](../specs/plc-runtime.md) |

## Split-role deployment — the details, parked

Kept here verbatim so the design is not lost; the rule it enforces lives in
[security.md](../specs/security.md).

```
iron server --role ui      DMZ / office VLAN    dashboards · REST read · WebSocket · MCP (read-only)
                           NATS identity: subscribe data.> only. No cmd.> credentials exist on this host.
iron server --role core    protected IT VLAN    Command Service · historian writer · alarm management
                           NATS identity: the only cmd.> publisher. No inbound from the DMZ except NATS.
```

| | single process (default) | split roles |
|---|---|---|
| Command Service credentials | on the server host | **only** on the `core` host |
| UI host compromised ⇒ can command a machine? | prevented by code + broker authz | prevented by code + broker authz **+ the credentials are not there** |
| Config, specs, `iron validate` output | identical | identical |
| Extra operational surface | — | one more host, one more deploy target |

Rules when implemented: a `--role ui` process MUST NOT be issued credentials
with any `cmd.>` rights and MUST refuse to start if it finds them; command
submissions from the UI role reach the Command Service only through the
broker on an authenticated request subject, and the `core` role applies the
full WRITE path ([command-path.md](../specs/command-path.md)); `iron deploy`
treats the roles as two targets, and a `ui`-only deploy MUST NOT touch
the `core` host.

## How an idea leaves this page

1. Its trigger fires — a real site, a real contributor, a real failure.
2. The spec section it points to is promoted from "deferred" to normative
   (status in frontmatter, no new ADR unless the decision itself changes).
3. The row is removed here and the roadmap phase that absorbs it is updated.

The opposite direction is allowed too: a v1 feature that no site uses by the
end of Phase 2 comes here, with its own trigger.
