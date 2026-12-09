---
status: proposed
type: decision
---

# ADR 0028 — One Way to Open a Local Store: iron-sqlite, Numbered Migrations, and Rollback by Restoring the Copy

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
   4. read the schema version and refuse a newer one before its schema,
      data, or journal mode is changed (`REQ-DEP-008`). The connection is
      read-write, so SQLite may create the `-wal` and `-shm` side files
      while it is open; the claim is about the store's content, not about
      the directory;
   5. switch to WAL with `synchronous=FULL` and refuse when SQLite does not
      confirm either (`REQ-DEP-006`);
   6. check integrity at the profile's level (`REQ-DEP-009`, decision 3);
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
3. **An integrity level per open, and one check per store per process
   start** (`REQ-DEP-009`). `EveryPage` runs SQLite's `quick_check`, which
   reads every page of the file. `HeaderAndSchema` reads the header and
   parses the schema — a few pages, whatever the file's size.
   `CheckedThisRun` checks nothing, for a second connection the same
   process opens to a store it has already checked. The alarm journal, the
   notification queue, and the edge buffer use `EveryPage`: they hold far
   less than the historian, though the journal grows with every entry.
   The historian's first open uses `HeaderAndSchema` and the runtime's
   second (reader) connection uses `CheckedThisRun`
   (`SqliteHistorian::open_again`). Damage elsewhere in the historian
   surfaces as SQLite's corruption error at the first query that reads the
   damaged page. A full check of the historian is not run anywhere today:
   doing it in the background would compete with ingest for the disk on
   the small machines IRON targets, and it is left for when a maintenance
   window exists. `PRAGMA quick_check(N)` is no bound: `N` caps the errors
   reported, not the pages read.
4. **A schema is a list of numbered migrations**, `&[Migration]`, numbered
   1, 2, 3, … in order; a misnumbered list is refused at open, so a gap or
   a duplicate cannot ship unnoticed. A migration is a SQL batch, so it can
   create tables, indexes, and triggers — the command journal's
   append-only triggers included. Each crate's version-1 schema became its
   migration 1, unchanged, so every existing file opens as it is.
   `SCHEMA_VERSION` is derived from the list, never written beside it.
5. **One rule for a store that cannot be trusted** — damaged, not a
   database, failing its integrity check, or newer than the binary: a store of
   record (historian, alarm journal, notification queue, command journal)
   refuses to open, with an error that names the problem and says how to
   recover, because starting on an empty file would hide what was lost and
   writing into it would lose more. The edge buffer is quarantined and the
   agent keeps acquiring (`REQ-EDG-033`), because its loss is reported,
   bounded by the historian's in-force rule, and outranked by acquisition.
   `iron-sqlite` reports which case it met (`Error::unreadable`); the
   store's crate applies the rule.
6. **Rollback restores the copy** (`REQ-DEP-010`–`REQ-DEP-012`, not built:
   they wait for `iron deploy` and are marked `pending` in the spec). Migrating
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

## How the version-1 fixtures were made

The files `crates/{iron-historian,iron-server,iron-notify,iron-edge}/tests/fixtures/*-v1.db`
stand for "a store written by the released code". They were written at
commit `6902db1`, the last commit before this change, by one throwaway
integration test per crate. The tests were run once and then deleted.
Each test called only that commit's public API:

- historian (`historian-v1.db`): `SqliteHistorian::open`, then one `write`
  of samples `zone.a` 1.5 at 1000 ms and 2.5 at 2000 ms, a gap for area
  `zone` from 3000 to 4000 ms, and an `ACTIVE` event of `zone.a`/`high`
  at 5000 ms;
- alarm journal (`alarms-v1.db`): `AlarmJournal::open` with the server
  tests' project, then `apply` of an `ACTIVE` event of
  `zone_1.temp`/`high` at `T0`;
- notification queue (`notify-v1.db`): `Store::open` with a 5 s busy
  timeout, then one batch that queues "Too hot" for `telegram`/`42` at
  priority 1 and sets the `last_seq` mark to 9;
- edge buffer (`buffer-v1.db`): `Store::open`, then one `write` putting a
  `zone.a` sample (1.5, Good, 1000 ms) as message 7, covered until 2000 ms,
  clean.

Each store was closed normally, so SQLite checkpointed its WAL into the
main file and no `-wal` file was left. Their SHA-256 sums at commit time:
`b5f668aa…` (historian), `ed71a0ee…` (alarms), `3129c77f…` (notify),
`30075d30…` (buffer). To audit them, check out `6902db1`, write the same
calls, and compare the tables. The bytes differ, because SQLite pages
carry change counters.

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

- What a full check of the historian would cost, measured once on a
  generated 1.03 GB historian (38 million samples over 200 tags, schema
  version 1). Environment: x86_64 laptop, Intel Core i7-1185G7, 8 threads,
  32 GB RAM, NVMe SSD (KIOXIA KBG5AZNV512G) under btrfs, release build;
  other builds were running on the machine at the same time. "Cold" means
  the file's pages were dropped from the OS cache with
  `posix_fadvise(DONTNEED)` before each run. Three runs each:
  - one `PRAGMA quick_check`: 31.6 s, 33.0 s, and 41.8 s cold; 15.7 s,
    17.2 s, and 17.9 s warm. The first version of this change ran it
    twice before the server bound its port;
  - `SqliteHistorian::open` (header and schema) followed by
    `open_again` (no check): 4.6 ms, 6.4 ms, and 11.4 ms cold; 9.0 ms,
    14.9 ms, and 23.7 ms warm.

  Nothing was measured on a Raspberry Pi or on an SD card.
- The historian is not checked page by page at all. Damage to a data page
  is found by the query that reads the page, not at start-up.
- The alarm journal, the notification queue, and the edge buffer still run
  `quick_check` at every start, and its time grows with the file. The
  queue and the buffer are bounded; the alarm journal grows with every
  entry it records, so its check grows with it. None of this was measured.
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

- A site needs a full check of its historian: run `quick_check` in a
  maintenance window, with `iron backup`, or as an explicit `iron` command,
  never before the server binds.
- The start-up of the alarm journal, the notification queue, or the edge
  buffer is measured and its `quick_check` turns out slow: move that store
  to `HeaderAndSchema` as well.
- A migration needs code, not SQL (rewriting values row by row): give
  `Migration` a function variant.
- `iron deploy` is built: its copy and restore implement `REQ-DEP-010` to
  `REQ-DEP-012`, and this ADR is revisited against what it learned.
