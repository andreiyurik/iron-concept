---
status: proposed
type: decision
---

# ADR 0021 — axum for HTTP and the WebSocket, in iron-server; the Role's Wiring in iron-runtime

## Context

`iron server --role all` is the first time the pieces run together: the
edge, the in-process transport, the tag engine and alarm journal
([ADR 0019](0019-alarm-journal-store.md)), the historian
([ADR 0018](0018-sqlite-historian.md)), schedules, and an HTTP API with a
WebSocket ([specs/api.md](../specs/api.md)). Three choices had to be made:
which HTTP stack, which crate serves HTTP, and which crate wires the role
together. `iron-cli` contains no logic, and the crate graph check
(`REQ-RWS-001`, `scripts/crate-graph.py`) must keep every READ-path crate off
the WRITE path — and the edge crate is on it, because it executes commands.

## Decision

1. **axum 0.8.9** (MIT), with default features off and `http1`, `json`,
   `query`, `tokio`, and `ws` on. It is a thin layer over hyper 1 and tower,
   both already the de-facto Rust HTTP foundation, and runs on the tokio
   runtime the workspace already uses. The WebSocket is axum's own, over
   tokio-tungstenite 0.29. Its API was read in the pinned source:
   `axum::serve(..).with_graceful_shutdown(..)`, `WebSocketUpgrade::on_upgrade`,
   `middleware::from_fn`, and `extract::ws::{Message, CloseFrame}`.
2. **The API lives in `iron-server`** (`iron_server::api`): handlers, the
   WebSocket session, the `Host`/`Origin` guard (`REQ-API-002`,
   `REQ-API-003`), the loopback-only listener (`REQ-SEC-002`), and the
   embedded UI assets ([ADR 0022](0022-ui-build-and-embedding.md)). The
   server crate is a READ-path crate, so the crate graph check proves that
   the code answering the network cannot reach a command handle. Handlers
   that touch SQLite — history queries, alarm actions, a subscription that
   waits for a commit — run on the blocking pool, never on an async task
   (`REQ-ENG-014`).
3. **A new crate, `iron-runtime`, wires the role.** It loads and validates
   the project, applies `--sim`/`--set`, opens the data directory, builds the
   in-process bus, starts the edge, runs the intake, the one-second journal
   tick, historian maintenance, and the HTTP server, and performs the
   ordered shutdown (`REQ-DEP-005`). It depends on `iron-edge` and on
   `iron-server`, so the crate graph check registers it as wiring, like
   `iron-cli`; it holds no logic the role does not need to exist. `iron-cli`
   gains `iron server`: argument parsing and printing, then
   `iron_runtime::run`.
4. **The historian gets two connections**: the intake's writer, which gates
   acknowledgement, and a reader shared by queries and maintenance behind
   one mutex. SQLite's WAL lets the reader see committed data while the
   writer commits; maintenance and the writer contend for the write lock,
   which the busy timeout and the intake's retry (`REQ-HIS-007`) absorb.

## Alternatives

- **actix-web** — mature and fast, but its own runtime model on top of tokio
  and a larger API; nothing IRON needs that axum lacks.
- **hyper directly** — no router, no extractors, our own WebSocket
  handshake; hundreds of lines of plumbing to own for no gain.
- **warp / poem / salvo** — smaller communities than axum; ADR 0009
  already names axum for the server.
- **HTTP in `iron-runtime`** — puts the network-facing code in a crate the
  crate graph check cannot constrain. Rejected: the guarantee that the API
  holds no write handle should be structural.
- **Wiring inside `iron-server`** — would make the server crate depend on
  `iron-edge`, a WRITE-path crate, and fail `REQ-RWS-001` by construction.
- **Wiring in `iron-cli`** — breaks "the CLI contains no logic" and makes
  the role untestable without spawning the binary.

## Trade-offs

- One more crate. It is the place the role's lifecycle lives; the
  alternative is that lifecycle leaking into the server crate or the CLI.
- axum brings hyper, tower, tokio-tungstenite, and sha1 into the dependency
  tree — fifty packages added to `Cargo.lock`. The binary grows accordingly; no size is
  claimed until it is measured on the reference hardware.
- The WebSocket protocol is hand-written JSON (`serde_json::json!`), not
  types generated into TypeScript as [ADR 0010](0010-svelte-for-the-ui.md)
  intends. With one client and a dozen message kinds that is cheaper today;
  generated types arrive when a second client or a widget contract needs
  them.
- One reader connection serializes history queries with maintenance. Bounded
  queries (`REQ-API-007`) and bounded maintenance runs keep that short; a
  pool of readers is the change if it is not.

## Revisit when

The plant-mode roles (`--role edge`, `--role server` over NATS) arrive —
the wiring splits then, and `iron-runtime` may become two entry points. Or
a measured latency or memory problem on the reference hardware points at the
HTTP stack. Or authentication lands and needs middleware axum's ecosystem
does not offer.
