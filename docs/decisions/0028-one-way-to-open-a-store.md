---
status: proposed
type: decision
---

# ADR 0028 — One Way to Open a Local Store: iron-sqlite, Numbered Migrations, and Rollback by Restoring the Copy

## Context

The historian ([ADR 0018](0018-sqlite-historian.md)), alarm journal
([ADR 0019](0019-alarm-journal-store.md)), edge buffer ([ADR 0020](0020-persistent-edge-buffer.md)),
notification queue ([ADR 0023](0023-notification-delivery.md)), and
command journal are SQLite stores. Each crate opened its own by hand, and
the copies had drifted. Only the edge buffer ran `quick_check`. The alarm
journal and the queue re-ran their `CREATE TABLE` batch for any older
version, which version 2 would have broken, and switched to WAL before
reading the version, so a newer binary's store was changed before it was
refused; only the historian re-read the version inside the transaction
that creates the schema. Permissions were set by `iron-runtime`, so a
store opened elsewhere took the umask's, and the runtime refused to start
when it could not pre-create the edge buffer, against `REQ-EDG-033`.

The `.deb` packaging and `iron deploy` need one answer to "what does a
binary do with a store it did not write".

## Decision

1. **A crate, `iron-sqlite`**, with `open(path, profile, migrations)` and
   `open_in_memory(migrations)`. Every store opens through it, in one
   order: create the file owner-only only when it is missing; set the busy
   timeout (5 s unless the store sets its own, as the queue does); apply
   and confirm the profile's locking mode; refuse a newer schema version
   before anything is changed; switch to WAL with
   `synchronous=FULL` and confirm it; check integrity; then, in one
   `BEGIN IMMEDIATE` transaction, re-read the version and apply every
   newer migration. The requirements are `REQ-DEP-004` and `REQ-DEP-006`
   to `REQ-DEP-009` in [deployment.md](../specs/deployment.md).
2. **Two durability profiles**, keeping the pragmas the stores had:
   `RECORD` (WAL, `synchronous=FULL`: historian, alarm journal,
   notification queue, command journal) and `BUFFER` (the same pragmas, for
   the edge buffer, without exclusive locking since
   [ADR 0070](0070-backup-and-restore.md)). `buffer_sync_ms` stays the
   edge's commit period, not a SQLite setting.
3. **The integrity check of `REQ-DEP-009` is a level per open:**
   `EveryPage` (`quick_check`), `HeaderAndSchema` (the historian's first
   open), `CheckedThisRun` (a second connection). A full historian check
   waits for a maintenance window; `quick_check(N)` bounds errors
   reported, not pages read.
4. **A schema is a list of numbered migrations** (`&[Migration]`, 1, 2,
   3, …; a gap or duplicate is refused at open). A migration is a SQL
   batch, so it can create triggers such as the command journal's
   append-only ones. Each version-1 schema became migration 1 unchanged;
   `SCHEMA_VERSION` is derived from the list.
5. **One rule for a store that cannot be trusted** (`REQ-DEP-008`,
   `REQ-DEP-009`): `iron-sqlite` reports the case (`Error::unreadable`);
   the owning crate refuses (a store of record) or quarantines (the edge
   buffer, `REQ-EDG-033`).
6. **Rollback restores the copy** (`REQ-DEP-010`, `REQ-DEP-011`): a
   migrated store is refused by the previous binary on purpose, so an
   upgrade copies the stores first and a rollback restores binary and
   copy together, saying what it sets aside. The package does this
   ([ADR 0038](0038-debian-package-and-systemd.md)).

`iron-sqlite` depends on `rusqlite` only and is shared by both paths in
`scripts/crate-graph.py`.

The version-1 fixtures (`crates/*/tests/fixtures/*-v1.db`) were written at
commit `6902db1` by throwaway tests using only its public API and closed
cleanly (no `-wal` left). Each holds what its `tests/schema.rs` asserts,
plus a `zone` gap 3000–4000 ms in the historian and the queued text "Too
hot" at priority 1. SHA-256 prefixes: `b5f668aa` historian, `ed71a0ee`
alarms, `3129c77f` notify, `30075d30` buffer. Audit by rerunning the calls
at `6902db1` and comparing tables, not bytes.

## Alternatives

- **In `iron-domain`** — it has no I/O and no runtime dependencies by rule.
- **In `iron-core`** — configuration only; the edge would pull in all of it.
- **In `iron-historian`** — the edge and notifier would depend on the historian.
- **`rusqlite_migration`** — covers the version, not the profile, check, permissions, or refusal order.
- **Down migrations** — double every change and silently lose what the newer binary wrote.
- **Quarantine every store** — an empty historian or journal would look healthy.

## Trade-offs

- Measured once on a generated 1.03 GB historian (x86_64 i7-1185G7, NVMe
  under btrfs, release build, machine otherwise busy, three runs):
  `quick_check` took 31.6–41.8 s cold and 15.7–17.9 s warm; header and
  schema plus a second unchecked open took 4.6–23.7 ms. Nothing was
  measured on a Raspberry Pi or an SD card.
- The other stores' `quick_check` grows with the file, the alarm
  journal's without bound; not measured.
- A damaged store of record stops the site until a copy is restored —
  intended, and a new way to fail. The runtime runs the edge memory-only
  when it cannot create the buffer. A large migration holds the write lock
  at start; a rollback discards what the newer binary wrote since the copy.

## Revisit when

- A site needs a full historian check: run it in a maintenance window,
  with `iron backup`, or as an explicit command, never before the server binds.
- Measured start-up shows `quick_check` slow on another store: move it to
  `HeaderAndSchema`.
- A migration needs code, not SQL: give `Migration` a function variant.
- A copy of every store at every upgrade is too slow or too large
  ([ADR 0038](0038-debian-package-and-systemd.md)).
