---
status: proposed
type: decision
---

# ADR 0023 — Notification Delivery: a Blocking ureq Client over rustls with Bundled Roots, and a SQLite Outbound Queue

## Context

[Notifications](../specs/notifications.md) are IRON's first outbound
internet traffic: HTTPS to the Telegram Bot API and, optionally, a
dead-man's-switch URL, from a server that on a farm is a Pi or mini-PC
behind a consumer router, shipped as one static binary. Three choices: the
HTTP client, where TLS trust comes from, and where the outbound queue
lives so a message survives a restart and a link outage (`REQ-NTF-012`).

What decides it: `cargo deny` passes and a new dependency is a reviewed
decision (`REQ-OPS-016`); CI builds natively on aarch64
([ADR 0018](0018-sqlite-historian.md)); the hook must return at once
(`REQ-ALM-020`) and delivery runs at a few requests a minute; tests never
touch the real API — the base URL is configurable and a fake server runs on
`127.0.0.1`.

## Decision

1. **`ureq` 3.6, blocking, with `rustls`.** Delivery is a plain function
   (`Dispatch::pump(now)`) the runtime calls on a blocking thread, with
   time as a parameter so tests need no sleeps. Status codes are returned,
   not errors, so the notifier classifies 429 and 4xx; redirects are not
   followed, so a request carrying the token is never re-sent elsewhere;
   connect and total timeouts are 10 s and 30 s by default.
2. **rustls with `aws-lc-rs`.** `ring` was first choice, but rustls
   0.23.48 deprecates it (no post-quantum key exchange) and warnings are
   errors. `aws-lc-sys` ships aarch64-linux bindings, so CI covers it.
3. **Bundled trust roots (`webpki-roots`)**, not the OS store: a Pi image
   without or with a stale `ca-certificates` would fail every request with
   an error a farmer cannot diagnose. The roots move with IRON releases.
4. **Licenses:** ISC (`aws-lc-rs`, `aws-lc-sys`, `rustls-webpki`,
   `untrusted`) joins the allow list as permissive; `webpki-roots`'
   CDLA-Permissive-2.0 is a per-crate exception.
5. **The queue is its own SQLite file, `notify.db`**, opened like every
   store ([ADR 0028](0028-one-way-to-open-a-store.md)). It holds queued
   messages (one row per message and recipient, in order), dropped counts,
   open escalation episodes, and two marks: the last journal entry routed
   and the last liveness message. A separate file keeps the alarm journal
   append-only and its schema its own.
6. **The hook only appends to memory.** `Hook::notify` pushes onto a
   bounded inbox and returns; `pump` routes it in one transaction that
   records the last routed sequence; after a crash `Dispatch::catch_up`
   re-reads the journal from there (`REQ-NTF-008`). No disk write happens
   under the server's commit lock.
7. **Secrets** come from `IRON_TELEGRAM_TOKEN` and `IRON_PING_URL`. A
   client error is reported as a fixed description of its kind, never its
   text; a Telegram error has the token replaced; `Debug` prints neither.

## Alternatives

- **`reqwest` with rustls** — `hyper`, `tower`, and an async surface for a few requests a minute; its blocking mode hides a runtime thread.
- **`hyper` directly** — TLS, timeouts, and proxies become IRON's code.
- **`ureq` 2.x** — 3.x is the maintained line and exposes the TLS provider and status handling.
- **Native TLS or the OS trust store** — runtime dependency on the host, against the static binary.
- **`ring` provider** — deprecated in rustls 0.23.48; revisit if restored.
- **The queue in the alarm journal's file** — couples an append-only schema with one that deletes on every delivery.
- **An in-memory queue** — a power cut during an outage becomes silence (`REQ-NTF-012`).

## Trade-offs

- `aws-lc-sys` is a large C build; a target without its bindings needs
  `cmake` or `bindgen`.
- Bundled roots age with the binary: a site that never upgrades IRON will
  one day fail TLS, visibly (`REQ-NTF-018`), and an upgrade fixes it. They
  also ignore a site's own CA, so a TLS-intercepting proxy cannot be used.
- A blocking request holds its thread up to 30 s; one in flight per
  recipient is fine for a handful of recipients.
- At shutdown an in-flight request is abandoned after the close grace; its
  thread sends nothing more and exits when the timeout ends. In embedded
  use (a second server in the same process, as tests and `iron dev` do)
  its last write to `notify.db` waits on the busy timeout, and if Telegram
  had accepted it, the message is sent once more.
- `ureq` prints the token-bearing path only at `trace`; before every
  request the notifier caps the process's level at `debug`, and a
  capturing logger in the tests enforces it.
- Delivery is at least once; the sequence number lets a person spot the
  duplicate.

## Revisit when

- rustls restores a supported `ring` provider, or `aws-lc-sys` fails to
  build on a target IRON ships for.
- An async HTTP client enters the workspace: one client beats two.
- A second channel needs something `ureq` lacks.
- A site must trust its own CA: add the system store or configured roots.
- A site needs to deliver to many recipients in parallel.
