---
status: draft
type: spec
depends-on: [deployment, config-lifecycle, testing]
---

# Operations and Engineering Gates

What it takes to run IRON for years and to trust code that is largely
machine-written: seeing inside the process, changing the configuration
format without stranding sites, getting a site back after a disk dies, and
the gates every change passes before it ships.

## Observability

- Retired: every role writing JSON objects to stdout. What every role
  writes to its process log, where, in which format, and how often is in
  [deployment.md](deployment.md#the-process-log)
  ([ADR 0032](../decisions/0032-process-log.md)). `REQ-OPS-001 ci retired`
- Every role MUST serve `GET /healthz` (the process is alive) and
  `GET /readyz` (it can do its job: configuration applied, storage writable,
  transport session up). Deploy health gates use `/readyz`. `REQ-OPS-002 ci pending`
- Every role MUST serve `GET /metrics` in Prometheus text format, bound to
  localhost unless configured otherwise. The minimum set: samples received
  and published, buffer depth and oldest buffered age, scan overruns,
  transport session state, command counts by final state, storage write
  latency, storage commits and pages written per store
  ([deployment.md](deployment.md#storage-wear)), connected UI sessions. `REQ-OPS-003 ci pending`
- What matters to an operator is also a system tag
  ([protocol-drivers.md](protocol-drivers.md)); `/metrics` is for whoever
  maintains the installation. Distributed tracing is out of scope for v1.

## Configuration format version

- The configuration format has one integer version. A project states it in
  the optional file `config/iron.yaml` (`format: 1`); an absent file means
  version 1, so the complexity budget holds ([cli.md](cli.md)).
- A binary MUST refuse a project whose format version is newer than it
  understands, with a diagnostic naming the required version. `REQ-OPS-004 ci pending`
- A release that changes the format incompatibly MUST ship an automatic
  migration, run as `iron upgrade`, that rewrites the project files to the
  new version and leaves a reviewable Git diff. A format change without a
  migration is a release blocker. `REQ-OPS-005 ci pending`
- A binary MUST read the previous format version, so a site can upgrade the
  binary first and the project second. `REQ-OPS-006 ci pending`

## Backup and restore

A site's state is exactly two things: the Git repository (configuration)
and the data directory (history, command journal, alarm state, edge buffer,
notification queue, users, certificates). A backup holds the second and
never the first. How to use the two commands:
[guides/backup.md](../guides/backup.md); why they work this way:
[ADR 0070](../decisions/0070-backup-and-restore.md).

- `iron backup FILE` MUST produce one consistent snapshot of the data
  directory while the site is running, without pausing polling, storage, or
  command handling: every sample the historian had committed when the
  command started is in it, and every sample older than the snapshot's
  edge buffer covers is in its history or its buffer. A store that is
  missing or damaged fails the backup. `REQ-OPS-007 integration`
- A snapshot MUST record the binary version, the configuration format
  version, and the [config hash](config-lifecycle.md#config-hash) the site
  last ran under. `REQ-OPS-008 integration`
- The snapshot MUST be written owner-only under another name, made durable,
  read back, and checked against its checksums before it is renamed to
  FILE, so a FILE that exists is whole. An existing FILE MUST NOT be
  replaced without `--overwrite`. `REQ-OPS-020 integration`
- Both commands run as root over a directory another user owns. What they
  open in the data directory they MUST open with that owner's rights, and
  only plain files, so a link there reaches nothing its owner could not.
  They MUST work in a new directory of their own and refuse a folder that
  other users of the computer can reach and change. `REQ-OPS-024 integration`
- Every plain file in `tls/` and `opcua/` is saved. What is not saved is
  named in the answer.
- `iron restore FILE` MUST refuse a snapshot of a newer binary, snapshot
  format, configuration format, or store schema, and MUST verify every
  checksum, the presence of every store, and each store's `quick_check`
  before it replaces anything. It MUST refuse while a site runs on the data
  directory (`REQ-DEP-028`). `REQ-OPS-009 integration`
- The restored data directory MUST take its place in one atomic step: a
  kill or a full disk at any moment leaves the whole old directory or the
  whole new one. The replaced directory MUST be kept beside it as
  `<data directory>.before-restore-<UTC time>`, and the answer names it. `REQ-OPS-021 integration`
- Restoring MUST NOT rewrite history: the command journal is restored as it
  was and is appended to afterwards, never truncated or edited. A command
  that was in flight ends as `OUTCOME_UNKNOWN` at the next start
  ([command-path.md](command-path.md)), and no command is sent because of a
  restore. `REQ-OPS-010 integration`
- A restored site MUST NOT send a notification that was queued or routed
  before the backup. Each recipient with messages waiting is told once how
  many are not sent; an episode goes on only while its alarm is
  unacknowledged in the restored journal; and the restored edge buffer
  counts as an unclean stop, so the start annunciates that alarm events
  since the backup may be lost. `REQ-OPS-022 integration`
- A snapshot records where the edge buffer was when `IRON_BUFFER_PATH` kept
  it anywhere but in `buffer.db` of the data directory. The restore MUST
  then print the command that puts the restored buffer there, or say what is
  missing when that folder does not exist or is not the service's, and MUST NOT announce a gap that only
  that buffer can mark. It refuses while an old buffer is still at that
  path. `REQ-OPS-023 integration`
- Text in a snapshot is not trusted: the restore MUST refuse a snapshot
  whose fields hold control or invisible characters or a relative path, and
  every answer shows such characters escaped. `REQ-OPS-025 integration`
- The answer names the history the next start deletes because it is older
  than its retention, and how to keep it. A start that deletes history
  writes one line about it to the process log.
- Restored users, passwords, and read tokens are those of the backup;
  sessions are not restored, so everyone logs in again. Rules in manual are
  those of the backup too, and the answer lists them: a rule switched since
  is not known.
- The answer of `iron restore` compares the project's config hash with the
  snapshot's and says when they differ. The restore procedure is: install
  the binary, check out the commit, restore the snapshot, start.
- In plant mode, which is not built, a snapshot covers the server's local
  state and records the database's own backup position; the database is
  backed up with its native tools.
- An edge buffer is restored together with the history it feeds, or not at
  all. On start the edge covers everything after its store's covered time
  with a downtime gap marker ([edge-agent.md](edge-agent.md#persistence)):
  restored with the historian from the same snapshot, that gap
  holds all the history the restore lost, and starts one second before it; restored alone onto a newer historian, it
  would mark as lost a stretch the historian holds. Without its buffer
  file an edge starts empty and sends no downtime marker.

## Engineering gates

IRON's code is expected to be written mostly by language models. That
changes where quality comes from: not from the author's care, but from what
a change must pass. These gates are requirements on the repository.

- Every requirement in the specs carries an identifier
  ([requirements index](../requirements.md)). A pull request that implements
  a requirement MUST add or extend a test that names the identifier. CI
  fails on a requirement no test names unless its marker says `pending`
  (not built) or `untested` (built, test owed), on such a marker once a
  test names the requirement, and on a test that names an identifier no
  spec defines or names one malformed
  ([ADR 0027](../decisions/0027-requirement-traceability-and-one-check.md)). `REQ-OPS-011 ci`
- The conformance vectors in `conformance/` are the executable form of the
  specs. The implementation MUST pass all of them, and a spec change that
  alters behavior MUST change the vectors in the same pull request. `REQ-OPS-012 ci`
- CI MUST run and require: formatting, the linter with warnings as errors,
  all unit, integration, and simulation tests ([testing.md](testing.md)),
  the conformance vectors, and the crate-graph check behind the READ/WRITE
  guarantee ([read-write-separation.md](read-write-separation.md)). `REQ-OPS-013 ci`
- CI MUST fail on a window of 8 consecutive lines of Rust under `crates/`,
  blank lines and lines of only brackets and separators not counted, that
  appears in two places, unless the window is listed in
  `scripts/duplicate-baseline.txt`; it MUST also fail on a listed window
  that no longer repeats, so the list only shrinks. A test helper two
  crates need lives in `iron-testkit`. `REQ-OPS-019 ci`
- Every crate MUST forbid `unsafe` code. An exception — a driver that needs
  a foreign library — is a named crate, listed in the repository, with its
  own review. `REQ-OPS-014 ci`
- `iron-domain` and every parser of untrusted input MUST be fuzzed
  ([testing.md](testing.md#fuzzing)), and `iron-domain` held to a
  line-coverage floor of 90%, a **target** until the first measurement. `REQ-OPS-015 ci pending`
- Dependencies MUST be pinned by a committed lockfile and checked in CI for
  known advisories and license compatibility
  ([testing.md](testing.md#dependency-checks)). A new dependency is a
  reviewed decision, not a side effect. `REQ-OPS-016 ci`
- An API of a third-party library MUST be verified against that library's
  current documentation for the pinned version. A model's memory of an API
  is not a source. `REQ-OPS-017 review`
- CI MUST do what the beginner's guides say, with the built program and in the
  guides' order: `first-project.md`, `alarms-and-commands.md` up to its first
  command, `plc-logic.md`, and the lessons in `guides/learn/`. The commands, files,
  and expected answers come from the Markdown. It MUST fail, with the file and the
  line, on an answer that differs, on a block it has no rule for, and on an exercise
  whose test does not fail before the solution and pass after it. It MUST print
  every step it did not run and why, and fail when that list changes unreviewed. `REQ-OPS-027 ci`
- Release artifacts MUST be reproducible from a tagged commit and published
  with checksums, signatures, and a software bill of materials. `REQ-OPS-018 ci pending`
- The project's site MUST be derived from `docs/`: the only page written for it
  alone is its first one, and a link that leads to no page or no section fails
  CI. It is published from `main` only, after these checks, and only while GitHub
  Pages is on for the repository. `REQ-OPS-026 ci`

What no gate provides: evidence from real hardware. A driver is
unproven until it has run against a physical device, and a release is not "production" until a
real site has run it ([roadmap](../business/roadmap.md)).
