---
status: proposed
type: decision
---

# ADR 0022 — The UI: Built by Vite in CI, Embedded by a Build Script, Never Committed

## Context

The auto-dashboard is a Svelte 5 + TypeScript application
([ADR 0010](0010-svelte-for-the-ui.md)) served from the `iron` binary
([visual-system.md](../specs/visual-system.md)). Building it needs Node.
Two people must not be blocked by that: the Rust contributor who runs
`cargo test` without Node, and the reviewer who should not read minified
JavaScript in a diff. The binary that ships must still carry the
dashboard.

## Decision

1. **The UI's source lives in `ui/`**: Svelte 5 with runes, TypeScript,
   built by Vite 8. Dependencies are pinned to exact versions in
   `package.json` and locked in `package-lock.json`: svelte 5.60.2,
   @sveltejs/vite-plugin-svelte 7.3.3, vite 8.4.2, typescript 6.0.3,
   svelte-check 4.7.9 (all MIT, TypeScript Apache-2.0) and, for the
   end-to-end test only, @playwright/test 1.65.2 (Apache-2.0). The bundle
   contains the Svelte runtime and nothing else at run time; the sparkline
   is hand-drawn SVG, so no chart library is shipped yet.
2. **`ui/dist/` is a build output and is not committed** (it is in
   `.gitignore`). CI builds it with a pinned Node (22.23.4) before building
   the binary, and the release build will do the same.
3. **`crates/iron-server/build.rs` embeds whatever `ui/dist/` holds** by
   generating one `include_bytes!` per file into `OUT_DIR`. No embedding
   crate is needed — rust-embed and include_dir were considered and add a
   dependency for twenty lines of build script. When `ui/dist/` is missing,
   the list is empty and `/` serves a short page that says the binary was
   built without the dashboard and how to build it; the API works the same.
   `iron server` prints the same warning at start.
4. **Hashed assets are cached forever, `index.html` never**: Vite names
   every asset by its content hash, so `/assets/*` is served `immutable` and
   `index.html` `no-cache`. A Content-Security-Policy of `'self'` applies to
   every response.

## Alternatives

- **Commit `ui/dist/`** — `cargo install` and every `cargo build` would carry
  the dashboard with no Node anywhere. Rejected for now: every UI change
  adds an unreviewable minified diff, two contributors building with
  different Node or dependency versions produce conflicting bundles, and
  CI would need a check that the committed bundle matches the source
  anyway. Reconsider when crates are published (see below).
- **`build.rs` runs `npm`** — makes Node a requirement of `cargo build` for
  everyone, the opposite of the goal.
- **rust-embed / include_dir** — both work and are permissively licensed;
  neither does more than the build script, and each is one more dependency
  to audit.
- **Serve the UI from disk at run time** — a second artifact to deploy next
  to a binary whose point is to be one file
  ([deployment.md](../specs/deployment.md)).

## Trade-offs

- A binary built with plain `cargo build` has no dashboard. The warning at
  start and the fallback page make that visible, never silent, but a
  contributor who wants the dashboard locally runs `npm ci && npm run build`
  in `ui/` once.
- `build.rs` watches `ui/dist/` (or `ui/` while it is missing), so Cargo
  rebuilds `iron-server` when the bundle changes; with `ui/node_modules/`
  present and no bundle, that watch scans the dependency tree.
- The bundle carries third-party code under the MIT licence (Svelte); the
  notices that a binary distribution owes are part of release packaging,
  which does not exist yet.
- The end-to-end job needs Node, a browser, and a built binary — the
  slowest CI job. It runs once per change, and it is the only test that
  proves the pieces work together in a browser.

## Revisit when

`iron` is published to crates.io or packaged for release — then either the
packaging step builds the UI, or the bundle is committed with a CI check
that it matches a fresh build. Or the UI grows a dependency whose licence
or size needs a decision of its own. uPlot (MIT, pinned in `ui/package.json`)
arrived with the trend screen: about 50 kB of the 150 kB bundle.
