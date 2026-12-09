---
status: proposed
type: decision
---

# ADR 0027 — One Way to Open a Local Store: iron-sqlite, Numbered Migrations, and Rollback by Restoring the Copy

## Context

IRON keeps four SQLite stores: the historian
([ADR 0018](0018-sqlite-historian.md)), the alarm journal
([ADR 0019](0019-alarm-journal-store.md)), the edge buffer
([ADR 0020](0020-persistent-edge-buffer.md)), and the notification queue
([ADR 0023](0023-notification-delivery.md)). A fifth, the command
journal, waits on the WRITE-path branch. Each crate opened its store by
hand — open the file, set the pragmas, check the schema version, create
the schema — and the four copies had drifted apart:

- Only the edge buffer ran `quick_check`. The other three opened a damaged
  file and failed later, at the first query that touched the damage.
- The alarm journal and the notification queue ran
  `found < SCHEMA_VERSION → execute_batch(SCHEMA)`, where `SCHEMA` is a
  list of `CREATE TABLE` statements without `IF NOT EXISTS`. Version 2 of
  either schema would have rerun those statements on every version-1
  file and failed on the first table that exists. Every schema is still
  at version 1, which is the only reason it had not shown.
- The alarm journal and the notification queue read the schema version
  after switching the file to WAL, so a store from a newer binary was
  changed before it was refused; the historian and the edge buffer read
  it first. They also read it outside the transaction that creates the
  schema, so two processes opening a new file at once could both try to
  create it; the historian read it again inside.
- File permissions were set by `iron-runtime` before each open, so a
  store opened anywhere else — a test, a future `iron edge` binary — was
  created with the umask's permissions. The runtime also refused to start
  when it could not pre-create the edge buffer, where the edge's own rule
  (`REQ-EDG-033`) is to run memory-only and report it.

The coming `.deb` packaging and `iron deploy` with rollback need one
answer to "what does a binary do with a store it did not write", so the
sequence has to exist once.

## Decision

1. **A crate, `iron-sqlite`, with one function** —
   `open(path, profile, migrations) -> Connection` — and
   `open_in_memory(migrations)` for tests and for the in-memory alarm
   journal. Every store opens through it. It holds the only copy of the
   sequence:
   1. create the file, owner-only (`0600`, whatever the umask), only when
      it is missing; an existing file's permissions are never changed
      (`REQ-DEP-004`, `REQ-DEP-006`). SQLite gives the `-wal` and `-shm`
      files the main file's permissions;
   2. set the busy timeout (5 s unless the store asks otherwise — the
      notification queue takes it from its settings);
   3. apply the profile's locking mode and refuse when SQLite does not
      confirm it;
   4. read the schema version and refuse a newer one **before anything is
      written**, the journal mode included (`REQ-DEP-008`);
   5. switch to WAL with `synchronous=FULL` and refuse when SQLite does not
      confirm either (`REQ-DEP-006`);
   6. run `quick_check` (`REQ-DEP-009`);
   7. in one `BEGIN IMMEDIATE` transaction, read the version again, apply
      every migration above it in order, record the last one's number in
      `PRAGMA user_version`, and commit (`REQ-DEP-007`).
2. **Two named durability profiles**, keeping today's pragmas exactly:
   `RECORD` (WAL, `synchronous=FULL`, normal locking: the historian, the
   alarm journal, the notification queue, and the command journal, where
   a second connection reads beside the writer) and `BUFFER` (the same
   plus `locking_mode=EXCLUSIVE`: the edge buffer, which one agent owns).
   `buffer_sync_ms` is not a SQLite setting but the edge's commit
   period, and stays in the edge agent's configuration.
3. **A schema is a list of numbered migrations**, `&[Migration]`, numbered
   1, 2, 3, … in order; a misnumbered list is refused at open, so a gap or
   a duplicate cannot ship unnoticed. A migration is a SQL batch, so it can
   create tables, indexes, and triggers — the command journal's
   append-only triggers included. Each crate's version-1 schema became its
   migration 1, unchanged, so every existing file opens as it is.
   `SCHEMA_VERSION` is derived from the list, never written beside it.
4. **One rule for a store that cannot be trusted** — damaged, not a
   database, failing `quick_check`, or newer than the binary: a store of
   record (historian, alarm journal, notification queue, command journal)
   refuses to open, with an error that names the problem and says how to
   recover, because starting on an empty file would hide what was lost and
   writing into it would lose more. The edge buffer is quarantined and the
   agent keeps acquiring (`REQ-EDG-033`), because its loss is reported,
   bounded by the historian's in-force rule, and outranked by acquisition.
   `iron-sqlite` reports which case it met (`Error::unreadable`); the
   store's crate applies the rule.
5. **Rollback restores the copy** (`REQ-DEP-010`–`REQ-DEP-012`). Migrating
   forward makes the previous binary refuse the store — on purpose, since
   it cannot read a schema it has never seen. So a rollback cannot swap
   the binary alone: `iron deploy` copies each store the new binary will
   migrate before starting it, and a rollback restores the previous binary
   together with those copies, stating what the restore discards. A binary
   reports the schema version it knows for each store, so a deploy knows
   which stores need a copy without opening them. Until `iron deploy`
   exists, the refusal's hint says the same in words.

`iron-sqlite` depends on `rusqlite` only. It is listed with the crates
shared by both paths in `scripts/crate-graph.py`: the edge (WRITE path)
and the historian, server, and notifier (READ path) all use it, and it
reaches neither path.

## Alternatives

- **Put it in `iron-domain`.** That crate has no runtime dependencies and
  no I/O by rule; SQLite is both.
- **Put it in `iron-core`.** It is the operations library and the only
  crate touching YAML; the stores have nothing to do with configuration,
  and the edge would have to depend on everything `iron-core` brings.
- **Put it in `iron-historian`.** The edge and the notifier would then
  depend on the historian for a helper, and the edge buffer's profile
  would live in a crate it has no other reason to know.
- **`rusqlite_migration`.** It keeps the version in `user_version` too, but
  it does not cover the profile, the integrity check, the owner-only file,
  or the refusal order, so the sequence would still be split between it
  and hand-written code; and it is one more dependency to audit for about
  forty lines of migration logic.
- **Migrations that run backwards.** A down migration for every up one
  would let a previous binary open a migrated store. It doubles every
  schema change, and a down migration that drops a column loses data the
  newer binary wrote — the same loss the copy makes, without saying so.
  Restoring a copy is one mechanism for every store and every change.
- **Quarantine everything.** Uniform, but a historian or alarm journal
  replaced by an empty file at start would present a plant with no
  history and no standing alarms as healthy.

## Trade-offs

- `quick_check` now runs at every open of every store, and its time grows
  with the file. On a large historian this lengthens start-up, and the
  runtime opens the historian twice (writer and reader). The cost has not
  been measured.
- The stores of record now refuse to start on damage they used to open
  and fail on later. A damaged file stops the site until someone restores
  a copy; that is the intent, but it is a new way to fail.
- When the runtime cannot create the edge buffer's file, it now runs the
  edge memory-only and reports it, as `REQ-EDG-033` says, instead of
  refusing to start.
- A migration that rewrites a large table runs inside one transaction at
  start, holding the write lock until it finishes.
- A rollback discards everything the newer binary wrote to a store since
  the copy. The alternative is not rolling back.

## Revisit when

- A measured start-up on a site's historian shows `quick_check` too slow:
  move the check of the stores of record into a scheduled maintenance run
  and keep it at open for the edge buffer.
- A migration needs code, not SQL (rewriting values row by row): give
  `Migration` a function variant.
- `iron deploy` is built: its copy and restore implement `REQ-DEP-010` to
  `REQ-DEP-012`, and this ADR is revisited against what it learned.
