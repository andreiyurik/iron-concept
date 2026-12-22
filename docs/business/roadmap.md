---
status: draft
type: business
---

# Roadmap

How IRON gets from a documented concept to a platform used in production by
factories, farms, and integrators. Phases overlap; milestones — not calendar
dates — define completion.

This is a hard project. The intersection of Rust, real-time web UI, and industrial
automation expertise is genuinely rare, and solo execution to maturity is
nearly impossible. The plan below is about creating the conditions where the
right people find the project — plus one structural advantage most open
source projects lack: [IndustrialPROFI](model.md), a revenue-generating
product in the same market, funds development time, supplies the warmest pilot
leads, and carries years of domain credibility.

## The honest challenge

```
Rust developer      — knows memory safety and async; has never seen a Modbus frame
Frontend developer  — knows Svelte and WebSockets; has never been on a factory floor
Automation engineer — knows S7 and commissioning; does not know Git or Rust
```

People with all three are nearly nonexistent. You do not find that team — you
build in public until it assembles itself. The sequence every successful
project followed: publish → someone comments → opens an issue → first PR →
contributor → maintainer → co-founder.

## Phase 0 — Foundation (overlapping with Phase 1 — the first code exists)

**Goal:** make IRON findable by the right people while the code is still small. People
who engage with specs before code exists are the highest-quality future
contributors.

- [x] Concept documentation published (this knowledge base)
- [ ] README that stops a senior Rust/TypeScript developer mid-scroll
- [ ] GitHub Discussions enabled — one thread per spec
- [ ] Reserve `getiron.dev`, `@getiron` handles
- [ ] First-contribution-in-30-minutes path in CONTRIBUTING.md
- [ ] NLnet Foundation grant application (€5–50k; best fit, lowest effort —
      apply first)

Promotion that works: a specific technical question on the Rust users forum
("Sharded tag state + WebSocket fan-out for 100k tags — architecture feedback
wanted"), r/rust + r/sveltejs + r/PLC for all halves of the audience, direct
outreach to maintainers of `tokio-modbus`, `opcua`, `axum`, and OpenPLC
("read your work on X, would value your view on this decision" — never
"please contribute"). The OpenPLC/Beremiz community is a natural ally, not a
competitor: OpenPLC + IRON is the fully open stack neither project can offer
alone (ADR 0007), and their education-and-maker audience is exactly IRON's
Level 1.

**Done when:** 50+ stars, 3+ substantive spec discussions, 1 person genuinely
interested in contributing.

## Phase 1 — Working Prototype (months 1–6)

**Goal:** prove the idea end-to-end on **one real site**, and extract `iron`
from it. Rails was pulled out of Basecamp, not designed ahead of it; IRON's
Basecamp is a greenhouse or an IndustrialPROFI pump station, built on the
single-binary default with no services. Nothing recruits like a working demo,
and nothing corrects a spec like a running one. Everything the site does not
need waits in [deferred.md](deferred.md).

**Who v1 is for, stated so it can be held to:** the integrator or engineer
who is comfortable with text files and Git — [Arman](../vision/personas.md).
The small site is served *through* that person, who sets it up once. The
engineer who works only with a mouse is served by the visual editor: a
table for tags, alarms, and commands arrives with its P2, and every
configuration edit already goes through one core operation set, so a
graphical layer has nothing to invent
([ADR 0014](../decisions/0014-config-edits-as-core-operations.md)). The
visual mimic editor is designed, prototype first
([ADR 0044](../decisions/0044-a-web-editor-of-edit-operations.md),
[vision](../vision/editor.md)); it is not part of this phase's slice, and its first phases (P0 and P1)
are absorbed by roadmap Phase 2 below.

The vertical slice, deliberately narrow:

- `iron new` → project scaffold → `iron dev` → Svelte dashboard with
  simulated data, hot-reloading on YAML edits ([the five-minute target](../specs/cli.md))
- `iron agent mcp` with three tools (`validate`, `explain`, `generate`) and
  `AGENTS.md` in the scaffold ([agent-interface.md](../specs/agent-interface.md))
  — the project is built with agents from day one, so the agent surface
  ships first, but small; the first AI-parity measurement is the Phase 2
  entry criterion
- Modbus TCP only (diagslave/real PLC), deadband + quality on the edge,
  with the addressing, block reads, and per-connection supervision of
  [protocol-drivers.md](../specs/protocol-drivers.md)
  — progress: the driver and the `iron-edge` READ path are wired into the
  `iron` binary by `iron server --role all`, with history, the alarm
  journal, the API, and a minimal auto-dashboard; tested against an
  in-process device and the simulator, with a browser end-to-end test in
  CI; the buffer persists to SQLite across restarts and power cuts within
  a stated window ([edge-agent.md](../specs/edge-agent.md#persistence)).
  `iron dev` adds hot reload and the diagnostics overlay on the simulator.
  No authentication (loopback only), and nothing has run on a real PLC
- The expression evaluator in `iron-domain` and derived tags
  ([expressions.md](../specs/expressions.md)) — small, and the first thing a
  real site asks for after its first dashboard
- The contracts that are expensive to retrofit, even with one binding each:
  transport ([transport.md](../specs/transport.md)), storage
  ([historian.md](../specs/historian.md)), the command envelope
  ([command-path.md](../specs/command-path.md)), the effective-config model
  and config hash ([config-lifecycle.md](../specs/config-lifecycle.md)), and
  the CI check on the crate graph that backs the READ/WRITE guarantee
- One threshold alarm → Telegram notification
  — progress: `iron server --role all` sends alarms to Telegram when
  `config/notifications.yaml` exists, with escalation, a persistent queue,
  a liveness message, a dead-man's-switch ping, and a delivery alarm;
  tested against a fake Bot API on loopback only — the real-bot check is
  the [manual procedure](../guides/telegram-notifications.md)
- Runs on a Raspberry Pi 4; installs as a Debian package with a systemd unit (amd64, arm64)
- `iron validate` for the implemented subset
- `iron generate from-io-list` — the Excel sheet the engineer already has
  becomes a validated project and a live auto-dashboard without a line of
  hand-written YAML ([device-types.md](../specs/device-types.md)). For this
  audience it is the real front door, so it ships in the first slice
- Lossless edit operations in `iron-core`
  ([config-lifecycle.md](../specs/config-lifecycle.md)), with the IO-list
  import as their first caller
- **The scaling benchmark — retire the core risk early.** The server
  architecture rests on one hypothesis: sharded tag state + per-subscription
  WebSocket fan-out handles plant scale on modest hardware. Measure it as
  soon as the vertical slice exists: 100k simulated tags, 50 concurrent
  operator sessions, on a fixed reference machine — publish latency, memory,
  and methodology in the repo. This converts the
  [architecture targets](../specs/architecture.md) into facts (or redesigns
  the weak spot while it is still cheap), and the write-up doubles as the
  Phase 1 deep-dive that recruits Rust contributors

Not in this phase: OPC-UA, mimics, and RBAC depth (Phase 2), S7 (Phase 3);
and WASM modules and the PLC runtime, which are deferred with triggers in
[deferred.md](deferred.md); the visual editor has its own phases in
[vision/editor.md](../vision/editor.md). Protocol
edge cases are the top schedule risk; one protocol done well beats four
half-done.

Contributor on-ramp: good-first-issues scoped to 2–4 hours, zero OT knowledge
required ("deadband filter for f32", "sparkline Svelte widget"),
every PR answered within 48 hours.

**Done when:** the demo is filmed and reproducible in under 10 minutes; 3–5
external contributors merged; 500+ stars; Show HN posted (only after the
demo works — HN rewards running code, not RFCs); NLnet submitted.

## Phase 2 — First Real Deployment (months 6–12)

**Goal:** production at one real plant. A single production installation is
worth more than 10,000 stars — it surfaces what no simulation reveals and
becomes the reference case that shortens every later sale.

- OPC UA client: built, not yet run against a PLC (S7-1200/1500, Beckhoff)
- Historian trends (rollups), alarm ack + escalation, basic RBAC
- SVG mimics ([visual-system.md](../specs/visual-system.md), Layer 2)
- The visual mimic editor, phases P0 and P1: the prototype, then binding
  ([vision/editor.md](../vision/editor.md))
- Runtime adjustments of alarm tuning, `iron diff --pull`
  ([config-lifecycle.md](../specs/config-lifecycle.md)) — the first night
  on a real plant is when this is needed
- Self-hosted installation guide: under 30 minutes on commodity hardware
- Plant mode — NATS + TimescaleDB on several hosts for the first site that outgrows
  one box, with in-place history migration from the single-binary default
  ([deployment.md](../specs/deployment.md))
- First production plant: an IndustrialPROFI client first (trusted
  relationship, controlled failure modes), CIS market second, Brazil's
  orphaned ScadaBR community third

Co-founder search turns active in this phase (technical: senior Rust engineer
with shipped production systems — domain knowledge transfers; business: B2B
industrial sales). Values alignment over skills; vesting with a cliff is
non-negotiable.

Grants: Sovereign Tech Fund (€100k+, needs production users — this phase
unlocks it), Rust Foundation (when the iron crates publish to crates.io).

**Done when:** 1 production installation with a written case study, 2–3
regular contributors, first revenue signal, 2,000+ stars.

## Phase 3 — Community and Enterprise (months 12–24)

- S7 driver (the CIS installed base): built, not yet run against a PLC; and — if their triggers have fired
  ([deferred.md](deferred.md)) — WASM modules on top
  of the plugin surface that already exists
  ([spec](../specs/extensions.md), [ADR 0008](../decisions/0008-extensions-beyond-elixir.md)):
  community drivers prove themselves as plugins, then graduate into core
- Enterprise tier launch: SSO, multi-site, compliance reporting — boundary
  per [model.md](model.md), defined publicly before the first sale
- PLC runtime exploration, strictly per
  [specs/plc-runtime.md](../specs/plc-runtime.md). PLC logic in Structured
  Text did not wait for this phase (owner's decision, 2026-12-22):
  [specs/plc-logic.md](../specs/plc-logic.md)
- Community milestones: first community-contributed protocol driver, first
  integrator publicly building on IRON, monthly community call
- Non-cash sponsorships: Hetzner OSS program (CI + demo infra), hardware
  vendors (Advantech, Kunbus — co-marketing, reference hardware), Rust and
  Svelte ecosystem endorsements

**Done when:** 5,000+ stars, 10+ contributors, first enterprise contract,
monthly recurring revenue exists, docs site live.

## Phase 4 — Scale (years 2–3)

Complete protocol suite (DNP3, BACnet, PROFINET, EtherNet/IP), managed cloud
historian, mobile operator app, IEC 62443 documentation package, formal
integrator certification, i18n (PT, ES, DE, KK, UZ, HI). Case study per
vertical: agriculture, food & beverage, water treatment, light manufacturing,
HVAC.

The inflection metric: 50+ integrator partners deploying without core-team
involvement.

**Done when:** 50+ production installations, 100+ lifetime contributors,
$100k+ ARR funding a core team of 3–5.

## Funding strategy

IndustrialPROFI revenue is the base: a defined monthly allocation of
development time, independent of grant cycles. Grants accelerate; they do not
gate.

| Source | Amount | When |
|---|---|---|
| NLnet Foundation | €5–50k | Phase 0/1 — apply first |
| Rust Foundation | $10–20k | Phase 1/2 — when crates publish |
| Sovereign Tech Fund | €100k–1M | Phase 2 — needs production users |
| Prototype Fund / NGI | varies | Phase 2/3 — needs EU partner |

**No VC before ~$1M ARR.** Venture capital solves "scaling faster than
revenue allows"; before that problem exists it creates board pressure, exit
pressure, and growth dynamics that conflict with open source health.

## Build in public

The mechanism by which contributors find the project:

- **Weekly devlog** (GitHub Discussions): what was built, what failed, one
  decision with its trade-offs. 300–500 words, unpolished. The developer who
  reads that you spent three days on a Modbus framing edge case trusts you
  more than any landing page.
- **Monthly deep-dive** (Rust users forum / dev.to): one specific problem,
  one specific solution. "Backpressure between a Rust poller and 50 WebSocket
  subscribers" works; "IRON v0.1 released" does not — nobody cares yet.
- **Frame problems to attract engineers:** not "we need help with drivers"
  but "OPC-UA session reconnect fails like this, here is what we tried" —
  engineers cannot resist a well-framed problem.
- **Respond to everything within 24–48h** in Phases 0–1. The contributor who
  gets a thoughtful same-day reply comes back; the one who waits three weeks
  does not.

## Risk register

| Risk | P | Impact | Mitigation |
|---|---|---|---|
| Solo burnout before co-founder found | High | Critical | IndustrialPROFI income stability; sustainable pace; co-founder by Phase 2 |
| Protocol edge cases consume all time | High | Medium | v0.1 = Modbus TCP only |
| No external contributors by Phase 1 end | Med | High | Aggressive build-in-public; tiny first issues; direct outreach |
| First production install fails publicly | Med | High | Pilot with a trusted IndustrialPROFI client first |
| Funded competitor copies the idea | Med | Medium | Community moat; OT depth is not copyable quickly |
| Key contributor leaves | Med | High | Two people per critical subsystem by Phase 2 |
| Grant rejections | Med | Medium | Parallel applications; bootstrap fallback |
| Apache 2.0 hostile fork | Low | Medium | Niche + community moat ([ADR 0005](../decisions/0005-apache-2-license.md)) |

## Open questions

- **Legal entity:** where to incorporate (KZ / NL Stichting / EE e-Residency)
  — needed before the first grant payment.
- **Co-founder equity:** defensible ranges 40–50% pre-revenue, 10–25% after
  first enterprise contract; 1-year cliff non-negotiable; document before any
  conversation.
- **Governance:** BDFL is right for Phases 0–2; revisit at ~20 regular
  contributors.
- **CLA:** decide before the contributor base makes dual-licensing
  impossible ([ADR 0005](../decisions/0005-apache-2-license.md)).
