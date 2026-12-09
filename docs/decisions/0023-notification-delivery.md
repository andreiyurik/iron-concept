---
status: proposed
type: decision
---

# ADR 0023 — Notification Delivery: a Blocking ureq Client over rustls with Bundled Roots, and a SQLite Outbound Queue

## Context

[Notifications](../specs/notifications.md) are IRON's first outbound
internet traffic: HTTPS requests to the Telegram Bot API and, optionally,
to a dead-man's-switch URL. They run on the server role, which on a farm is
a Raspberry Pi 4 or a mini-PC behind a consumer router, deployed as one
static binary ([deployment.md](../specs/deployment.md)). Three choices had
to be made: the HTTP client, where TLS trust comes from, and where the
outbound queue lives so that a message survives a restart and a link
outage (`REQ-NTF-012`).

Constraints that decide it:

- `cargo deny` passes on [`deny.toml`](../../deny.toml) for the workspace
  ([testing.md](../specs/testing.md#dependency-checks)), and a new
  dependency is a reviewed decision (`REQ-OPS-016`).
- The workspace builds and tests natively on aarch64 in CI
  ([ADR 0018](0018-sqlite-historian.md)).
- The notifier is a library behind a synchronous hook (`REQ-ALM-020`): the
  hook must return at once, and the delivery work happens elsewhere, at a
  rate of a few requests a minute — one message per second per chat is
  Telegram's own guidance.
- Tests never touch the real Telegram API: the base URL is configurable and
  the tests run a fake server on `127.0.0.1`.

## Decision

1. **`ureq` 3.6, blocking, with its `rustls` feature.** The notifier's
   delivery step is a plain function (`Dispatch::pump(now)`) that the
   runtime calls on a blocking thread; a blocking client fits it without an
   async runtime, and time is a parameter, so tests drive escalation,
   backoff, and liveness with a manual clock and no sleeps. The agent is
   configured explicitly: HTTP status codes are returned, not turned into
   errors, so 429 and 4xx are classified by the notifier; redirects are not
   followed, so a request carrying the token is never re-sent elsewhere;
   connect and total timeouts are set (10 s and 30 s by default).
2. **TLS is rustls with `aws-lc-rs` as the crypto provider**, the provider
   `ureq`'s `rustls` feature selects. `ring` was the first choice for its
   smaller C build, but rustls 0.23.48 deprecates its `ring` provider for
   lacking post-quantum key exchange, and warnings are errors here.
   `aws-lc-sys` builds its C code with `cc` on Linux and ships
   pre-generated bindings for `aarch64-unknown-linux-gnu`, so the aarch64
   CI job covers it.
3. **Trust roots are bundled: `webpki-roots`** (Mozilla's CA set, compiled
   in), not the operating system's store. The binary is static and the
   container image minimal; a Pi image without `ca-certificates`, or with a
   stale one, would otherwise fail every request with an error a farmer
   cannot diagnose. The roots move with IRON releases.
4. **Licenses:** the TLS stack brings ISC-licensed crates (`aws-lc-rs`,
   `aws-lc-sys`, `rustls-webpki`, `untrusted`); ISC is a permissive
   OSI-approved license compatible with Apache-2.0 and is added to the
   allow list. `webpki-roots` is data under CDLA-Permissive-2.0 and is
   allowed for that crate only, as an exception.
5. **The queue is SQLite, through the workspace's `rusqlite` 0.41.1 with
   `bundled`**, in its own file `notify.db` in the data directory, as the
   historian, the alarm journal, and the edge buffer are
   ([ADR 0018](0018-sqlite-historian.md), [ADR 0019](0019-alarm-journal-store.md),
   [ADR 0020](0020-persistent-edge-buffer.md)). WAL with
   `synchronous=FULL`, both checked when the store opens; schema version in
   `PRAGMA user_version`. Tables: the queued messages (one row per message
   and recipient, in queue order), dropped counts per recipient, open
   escalation episodes, and two marks — the last journal entry routed and
   the last liveness message. A separate file keeps the journal's store
   append-only and its schema the journal's own.
6. **The hook only appends to memory.** `Hook::notify` pushes the entry and
   the tag's state onto a bounded in-memory inbox and returns. `pump` routes the
   inbox in one transaction that also records the last routed sequence
   number; after a crash, `Dispatch::catch_up` re-reads the journal from
   that number (`REQ-NTF-008`). No disk write happens under the server's
   commit lock.
7. **Secrets:** the token is read from `IRON_TELEGRAM_TOKEN` and the ping
   URL from `IRON_PING_URL` by the runtime. An error from the HTTP client
   is reported as a fixed description of its kind, never its own text,
   which can quote the URL; a Telegram error description has the token
   replaced; the `Debug` forms of the channel and the ping print neither.

## Alternatives

- **`reqwest` with rustls.** The common choice, and async; it brings
  `hyper`, `tokio` networking features, `tower`, and more for a client
  that sends a few requests a minute. Its blocking mode runs a hidden
  runtime thread. Rejected for size and for an async surface the notifier
  does not need.
- **`hyper` directly.** Smallest dependency on paper, but TLS, connection
  handling, timeouts, and proxies would be IRON's code to write and review —
  more surface than the one feature needs. Rejected.
- **`ureq` 2.x.** The version already in many lockfiles, but 3.x is the
  maintained line and exposes the TLS provider and status handling this
  needs. Rejected.
- **Native TLS (OpenSSL) or the OS trust store.** A runtime dependency on
  the system's OpenSSL and certificate bundle, against the static-binary
  deployment. Rejected.
- **`ring` as the crypto provider.** Deprecated in rustls 0.23.48, see
  above. Rejected for now; revisit if rustls restores it.
- **The queue in the alarm journal's database.** One file fewer, but the
  journal is append-only and the queue deletes on every delivery; mixing
  them couples two schemas and two write patterns. Rejected.
- **A queue in memory only.** Loses every waiting alarm on a restart and
  turns a power cut during a link outage into silence. Rejected by
  `REQ-NTF-012`.

## Trade-offs

- `aws-lc-sys` is a large C build: it lengthens a clean build, and a
  target without pre-generated bindings would need `cmake` or `bindgen`.
- Bundled roots versus the system store, on a Pi with an old CA store.
  - **System roots** would tie delivery to the host's certificate bundle.
    A Raspberry Pi OS image that is rarely updated, or a minimal container
    without `ca-certificates`, fails as soon as Telegram's chain moves to a
    root the old bundle lacks, and the farmer sees TLS errors that IRON
    cannot explain or fix.
  - **Bundled roots** make IRON's trust independent of the host and the
    same on every site. The cost is that they age with the IRON binary
    instead: a site that never upgrades IRON will, in years, fail the same
    way. The failure is visible (`REQ-NTF-018`, the delivery alarm), and
    the remedy is an IRON upgrade, which IRON controls.
  - Bundled roots also ignore a site's own CA. A network that intercepts
    TLS with a corporate proxy certificate cannot reach Telegram through
    it. Supporting that means adding the platform verifier or extra roots
    as an option, which is a revisit trigger below.
- A blocking request holds its thread for up to the total timeout (30 s).
  With one request in flight per recipient and a handful of recipients,
  that is one thread; a site with many recipients would want requests in
  parallel.
- A request in flight at shutdown is abandoned after the close grace;
  the delivery thread lives on until the request's timeout ends, then
  exits. It sends nothing more: every later send and ping of that round is
  refused locally once the stop flag is set. In embedded use — a second
  server started in the same process right away, as tests and `iron dev`
  do — its one last write to `notify.db` waits on SQLite's busy timeout
  like any second connection, and if Telegram accepted the abandoned
  request, the new server sends that message once more (at least once).
- `ureq` prints request paths, which carry the token, only at `trace`
  level. Before every request the notifier lowers the process's maximum
  log level to `debug` if it is higher; at `debug` `ureq` masks the path.
  A capturing logger in the tests enforces it.
- At-least-once delivery: a timeout after Telegram accepted a message
  sends it again. Accepted in the spec; the sequence number in each message
  lets a person recognize the duplicate.

## Revisit when

- rustls restores a supported `ring` provider, or `aws-lc-sys` fails to
  build on a target IRON ships for.
- An async HTTP client enters the workspace for another feature (for
  example the HTTP API of the server role): one client is better than two.
- A second channel (email, webhook) needs something `ureq` lacks.
- A site must trust its own CA (a TLS-intercepting proxy): add the system
  store or configured roots as an option.
- A site needs to deliver to many recipients in parallel.
