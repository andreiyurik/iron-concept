---
status: draft
type: spec
depends-on: [architecture, cli, security, transport, config-lifecycle]
---

# Deployment

IRON runs on your hardware, in your network, under your control. Cloud is
optional — not the default. And the default is **one binary, no services**:

```
Default    iron new && iron dev / iron server      one binary · SQLite · in-process bus · no Docker, no NATS, no Postgres
Plant      iron deploy --target plant              same binary + NATS JetStream + TimescaleDB · Kamal 2 · LAN server
Edge       iron deploy --target edge_01            the edge role on a Pi / mini-PC in the OT zone · Kamal 2
Cloud      iron deploy --target cloud              optional VPS · Kamal 2
```

The single binary is not a "lite edition" — it is IRON. Plant mode is the
same binary told where the broker and the database are, for when a site
outgrows one box. Rails ships SQLite by default and Postgres when you need
it; IRON does the same ([ADR 0009](../decisions/0009-rust-for-the-server.md)).

## Default — one binary, zero services

A greenhouse, a workshop, a pump station, and a developer's laptop all get the
same thing: one installable artifact and zero operational surface.

```bash
iron new greenhouse && cd greenhouse
iron dev                     # simulator on, hot reload, dashboard on :4000
iron server                  # the same thing on the Pi, pointed at real hardware
```

What changes when a site moves to plant mode — and what deliberately does not:

| | default (one binary) | plant |
|---|---|---|
| Transport binding | In-process channel | NATS JetStream |
| Storage engine | SQLite | TimescaleDB |
| Processes | `iron server --role all`: edge + server + UI in one process | `--role edge` on OT hosts, `--role server` on the LAN |
| Tag specs, commands, alarms, UI, CLI | **identical** | **identical** |
| Scope ceiling (target, unmeasured) | ~2,000 tags, one host | plant scale, several hosts |

Transport and storage are **independent choices** behind two contracts —
[transport.md](transport.md) and the storage contract in
[historian.md](historian.md). "Default" and "plant" are the two conventional
combinations, not the only legal ones: a site with one remote edge may run
NATS and keep SQLite. The first remote edge does not force a database
migration.

Normative rules:

- The configuration format is byte-identical between modes. `iron validate`
  output for a project MUST NOT depend on the mode. `REQ-DEP-001 integration pending`
- `iron deploy --target plant` from a single-binary site migrates in place:
  same YAML, history exported into TimescaleDB, nothing relearned. The
  default is a starting point, never a trap.
- The default mode preserves the architectural invariants that matter at any
  size: READ/WRITE separation (in-process, the command executor remains a
  distinct module behind the same Command Service API), quality semantics,
  append-only command journal, LOCF history semantics.
- The default intentionally trades the "one database" principle
  ([ADR 0004](../decisions/0004-timescaledb.md)) for the "five minutes to
  first dashboard" principle — at 40 sensors, operational simplicity
  outranks engine uniformity.

### The single-process role

What `iron server --role all` ([cli.md](cli.md#iron-server)) runs, and the
defaults that let it run with no configuration beyond `config/tags/`:

- The process MUST run one edge with the edge id `local`, owning every
  area of the project, joined to the server by the in-process transport
  binding ([transport.md](transport.md)). Its system tags are therefore
  `_iron.local.…`. `REQ-DEP-003 integration`
- The **data directory** is `--data-dir`, else `IRON_DATA_DIR`, else
  `/var/iron`. The process MUST keep its durable state there and nowhere
  else — the historian in `historian.db`
  ([ADR 0018](../decisions/0018-sqlite-historian.md)), the alarm journal
  in `alarms.db` ([ADR 0019](../decisions/0019-alarm-journal-store.md)),
  the edge buffer in `buffer.db` unless `IRON_BUFFER_PATH` names
  another file ([edge-agent.md](edge-agent.md#persistence)), and, when
  notifications are configured, their outbound queue in `notify.db`
  ([notifications.md](notifications.md#delivery)), the command journal
  in `commands.db` ([command-path.md](command-path.md)), the users and
  sessions in `auth.db`, and a listener's self-signed certificate in
  `tls/` ([security.md](security.md#authentication-and-authorization)) —
  creating the directory when it is missing, and MUST refuse to start,
  with a message naming the directory, when it cannot. On Unix a
  directory the process creates is made accessible to its owner only
  (`0700`), and every database file it creates readable and writable by
  its owner only (`0600`), whatever the umask: history and alarm state
  are plant data. An existing directory's permissions are never changed:
  the process refuses to start when group or others can write to it or
  when another user owns it, and warns when group or others can read it. `REQ-DEP-004 integration`
- The site id is the name of the project directory.
- The server's clock work runs on a schedule: the alarm journal and the
  lapse of current values (`REQ-ALM-017`, `REQ-ENG-013`) are brought up to
  date every second, and historian maintenance — rollups, then retention
  (`REQ-HIS-015`) — runs every minute, each run bounded.
- The HTTP listener defaults to `127.0.0.1:4000`; off loopback it serves
  HTTPS only ([security.md](security.md#the-listener-and-tls)).
- On SIGINT or SIGTERM the process MUST shut down in this order: stop
  accepting HTTP requests and close every WebSocket; stop acquisition and
  commit the edge buffer; store, commit, and acknowledge every message the
  edge had already handed to the transport; close the databases; exit
  with status 0. A message the edge had acquired but not yet handed over
  stays in its buffer and is replayed by the next run (`REQ-EDG-021`).
  No client can hold the shutdown: connections still open after a few
  seconds are dropped. `REQ-DEP-005 integration`
- The process MUST run as a fixed list of subsystems, registered in this
  order and stopped in the reverse, one at a time: historian maintenance,
  the schedule (the clock work above), intake, the Command Service
  ([ADR 0031](../decisions/0031-the-first-write-path.md)),
  the edge, the notifier, HTTP. Each stop is bounded — 15 s for HTTP,
  25 s for the edge (20 s to drain its buffer, 5 s to end its tasks),
  20 s for intake, 5 s for the rest — and a subsystem still running
  after its bound is cut off with one `warn` line naming it. A cut-off
  subsystem's tasks have ended before the next one is stopped; work they
  handed to a thread — a store write in flight, the notifier's
  delivery — finishes on its own, and the store's busy timeout covers a
  reopen that meets it. At exit such work gets 5 s more and is then
  abandoned, 85 s in all.
  ([ADR 0034](../decisions/0034-one-subsystem-contract.md)) `REQ-DEP-018 integration`
- If a subsystem ends while the process was not asked to stop — it
  returns, fails, or panics — the process MUST log one `error` line
  naming the subsystem and the reason, stop every other subsystem as
  above, and exit with status 2, so an unattended site never runs with
  part of itself dead. A subsystem that fails while stopping is logged
  with one `error` line, `subsystem failed while stopping`, naming it and
  the reason, and the exit status is 2 too. The notifier's delivery
  thread is the one exception: its failure keeps the process running and
  is shown as a standing alarm (`REQ-NTF-029`). `REQ-DEP-019 integration`
- The process MUST keep one signal, true only while every subsystem runs
  and no stop has begun — the signal a systemd watchdog, not built yet,
  is to report. `REQ-DEP-020 integration`

## Local stores

Every role keeps its durable state in SQLite files: the historian, the
alarm journal, the command journal, the notification queue, the user
store ([security.md](security.md#users)), and the edge buffer. They are all
opened the same way ([ADR 0028](../decisions/0028-one-way-to-open-a-store.md)):

- Opening a store MUST create its file readable and writable by its owner
  only when the file is missing, and MUST NOT change the permissions of a
  file that exists (`REQ-DEP-004`). It MUST then apply the store's
  durability profile and refuse to open when SQLite does not confirm it:
  write-ahead logging with `synchronous=FULL` for every store, and an
  exclusive lock for the edge buffer, which one agent owns. `REQ-DEP-006 integration`
- A store's schema MUST change only through numbered migrations, 1, 2,
  3, … in order, that the binary applies at open: every migration the store
  lacks, in order, inside one transaction that also records the new
  version in the file. A migration that fails leaves the store at the
  version it had. A store written by any earlier release therefore opens,
  with its data, upgraded by the migrations it lacks. `REQ-DEP-007 integration`
- Opening a store whose schema version is newer than the binary knows
  MUST change neither its schema, its data, nor its journal mode; SQLite
  may still create its `-wal` and `-shm` side files while the connection
  is open. The historian, the alarm journal, the notification queue,
  and the user store refuse to open it with an error naming both versions and how to
  roll back ([below](#upgrades-and-rollback)); the edge buffer quarantines
  it and keeps acquiring (`REQ-EDG-033`). `REQ-DEP-008 integration`
- Each store MUST be checked once per process start, when it is first
  opened, and a second connection the same process opens to it MUST NOT
  check it again. The alarm journal, the notification queue, the user
  store, and the edge buffer run SQLite's `quick_check`, which reads every page. The
  historian, which grows to gigabytes, is checked by reading its header
  and parsing its schema only; damage elsewhere in it is found by the
  first query that reads the damaged page, which fails as damaged. A store
  that fails its check, or that SQLite calls corrupt or not a database,
  is handled by one rule:
  a store of record — the historian, the alarm journal, the notification
  queue, the user store — refuses to open, with an error that says to restore the last
  copy, because starting on an empty one would hide what was lost; the
  edge buffer, whose loss the agent reports and the historian's in-force
  rule bounds, is quarantined and the agent keeps acquiring
  (`REQ-EDG-033`). `REQ-DEP-009 integration`

## The process log

A running site answers three questions in three places
([ADR 0032](../decisions/0032-process-log.md)): how healthy the plant and
IRON are now and were yesterday — the `_iron.*` system tags, on the
dashboard and in history; what went wrong, when, and why — the process
log, read with `journalctl -u iron`; and who did what — the alarm journal
([ADR 0019](../decisions/0019-alarm-journal-store.md)) and the command
journal ([command-path.md](command-path.md)). An operator's action is
recorded in its journal; the log may mention it but is never its only
record. How to read the log on a site:
[guides/reading-the-logs.md](../guides/reading-the-logs.md).

- `iron server` and `iron dev` MUST write their process log to stderr —
  stdout stays the command's own output — one event per line:
  `<level> <subsystem>: <event>` followed by `key=value` fields, a value
  with spaces or quotes in double quotes, the subsystem being the crate
  that logged without `iron_` (`edge`, `runtime`, `sqlite`). A line
  carries no timestamp and never an ANSI escape; a message of several
  lines is written as several lines. When stderr is the systemd journal —
  `JOURNAL_STREAM` names the device and inode of the process's stderr —
  every line MUST start with its syslog priority: `<3>` error, `<4>`
  warn, `<6>` info, `<7>` debug. `REQ-DEP-013 integration`
- The level MUST be `--log LEVEL`, else `IRON_LOG`, else `info` for `iron
  server` and `warn` for `iron dev`, whose stdout already narrates its
  start and every reload. A level is one of `off`, `error`, `warn`,
  `info`, `debug`, `trace`; any other word refuses to start — exit 2,
  nothing started — naming the six. `REQ-DEP-014 integration`
- At `info`, the process MUST log: its start, with the site, version,
  configuration hash, the number of tags, connections, and alarms, the
  sources (devices or simulator), the data directory, the listen
  address, and the notifications; each store created, and each store
  migrated with both schema versions (`REQ-DEP-007`); an edge buffer
  store quarantined or unavailable (`warn`, `error`); each device
  connection coming up, and going down (`warn`) with its cause
  (`unreachable`: no TCP connection; `no-answer`: connected, no reply);
  a device exception, an undecodable value, and a unit id mismatch
  (`warn`); each `iron dev` reload applied or not applied; a shutdown
  request with its signal, and the completed stop; a panic, as one `error`
  line with the thread and the source location; and for a subsystem that
  keeps running while it fails — the notifier, the edge buffer store's
  writes, historian maintenance, a connection task that was restarted —
  its first failure (`warn` or `error`) and its recovery. `REQ-DEP-015 integration`
- Repeated events MUST NOT flood the log. A line is written when a state
  changes, not per attempt: a connection that stays down through any
  number of reconnect attempts is one line. A connection writes at most
  3 lines per 60 s; a change beyond that is held, and once the 60 s
  pass one line gives the current state and the number of changes it
  covers (`changes=N`), and a change still held when the process stops
  is written as it stops, so the last state is always logged. The same
  failure repeated under the same key — one device exception on every
  poll — is one line per 60 s, which counts the repeats it held back
  (`suppressed=N`). `REQ-DEP-016 unit`
- The log MUST print only IRON's own records: a record of a third-party
  library is dropped at every level, so no HTTP client, TLS, or SQLite
  library can print a request path, a header, or a secret into it
  (`REQ-NTF-020`, [security.md](security.md)). The log MUST NOT contain a
  sample's value, a poll's result, a request or response body, a secret,
  or an alarm transition. `REQ-DEP-017 integration`

## Upgrades and rollback

A binary that migrates a store forward leaves a file the previous binary
refuses (`REQ-DEP-008`). Rolling the binary back alone therefore cannot
work; rolling it back together with the stores it migrated does.

**Not built yet.** `REQ-DEP-010` to `REQ-DEP-012` wait for `iron deploy`;
nothing implements or tests them today, and until then the refusal's
hint states the rollback in words.

- Before `iron deploy` starts a binary whose schema version for any local
  store is higher than the version of that store on the target, it MUST
  take a consistent copy of each such store — with the previous binary
  stopped, or through SQLite's online backup — and record it with the
  previous binary's version. A deploy that cannot take the copy MUST NOT
  start the new binary. `REQ-DEP-010 integration pending`
- Rolling back MUST restore the previous binary together with the copies
  taken before its upgrade, and MUST NOT start the previous binary on a
  store a newer binary migrated. It states before it acts what the
  restore discards: everything the newer binary wrote to those stores
  since the copy. `REQ-DEP-011 integration pending`
- A binary MUST report the schema version it knows for each local store,
  so a deploy can tell which stores an upgrade migrates without opening
  them. `REQ-DEP-012 integration pending`

## Development

`iron dev` is the default mode plus the simulator plus hot reload
([cli.md](cli.md)). It needs nothing installed but the `iron` binary — no
Docker, no Windows-vs-Linux difference, no services. This is the five-minute
path and it is the acceptance test of every release. Its history and alarm
state go to `.iron/` inside the project, never to the production data
directory (`REQ-CLI-007`).

`iron dev --plant` (not implemented yet) starts the generated Compose stack (`iron server --role
server`, `iron server --role edge` with simulated sources, `timescaledb`,
`nats -js`) for developers
who need to exercise the plant topology locally. It is the exception, not
the entry point.

## Why local-first

- **Data sovereignty** — sensor data, alarms, and history stay inside the plant
- **No internet dependency** — the plant keeps running if the uplink dies
- **Regulatory** — some industries prohibit operational data leaving the facility
- A $150 mini-PC or an existing office PC is a fully capable IRON server for
  most plants (sizing: [guides/hardware.md](../guides/hardware.md))

## Plant — LAN server with NATS and TimescaleDB

Deploy to any Linux machine on the plant network when a site outgrows one
box: more than one host, or more than ~2,000 tags.

```yaml
# config/deploy.yml
service: iron
image: ghcr.io/getiron/iron
servers:
  web: ["192.168.1.100"]
proxy:
  host: iron.local
  ssl: false                  # LAN; enable with a domain + cert
registry: { server: ghcr.io, username: you, password: [KAMAL_REGISTRY_PASSWORD] }
env:
  clear: { IRON_HOST: iron.local, NATS_URL: "nats://nats:4222" }
  secret: [IRON_SECRET_KEY, DATABASE_URL]
accessories:
  db:
    image: timescale/timescaledb:latest-pg16
    host: 192.168.1.100
    port: "127.0.0.1:5432:5432"
    volumes: ["/var/lib/iron/postgres:/var/lib/postgresql/data"]
  nats:
    image: nats:latest
    host: 192.168.1.100
    port: "127.0.0.1:4222:4222"
    cmd: "-js --store_dir /data"
    volumes: ["/var/lib/iron/nats:/data"]
```

Secrets live in `.kamal/secrets` (gitignored). Then:

```bash
kamal setup                  # first time: installs Docker, starts everything
iron deploy --target plant   # subsequent: zero-downtime
kamal app logs --since 1h
kamal rollback               # instant rollback
```

Deploy contract:

- The old container keeps running until the new one passes health checks; a
  failed health check aborts the deploy with the old version untouched.
- Database migrations run before the new container starts and MUST be
  backwards-compatible with the running version; `iron deploy` refuses
  migrations not flagged as such. `REQ-DEP-002 integration pending`
- Every deploy records the Git commit and the config hash on the target —
  this is what `iron diff` checks against. How configuration is applied,
  what survives an apply, and why a deploy refuses to overwrite un-pulled
  adjustments are specified in [config-lifecycle.md](config-lifecycle.md).

### Split roles (deferred)

The same binary can later run as `iron server --role ui` in a DMZ with no
command credentials and `--role core` in the protected zone — a stronger form
of the contour rule in [security.md](security.md). Deferred, with its
trigger, in [business/deferred.md](../business/deferred.md).

### When the server dies

> **Status: not designed yet.** IRON has no high-availability specification.
> What follows is what the architecture already gives a site, and what it
> does not.

What a single-server site has today, by design:

- **The plant keeps running.** Control lives in the PLCs; IRON is
  supervisory.
- **Nothing is lost.** Each edge buffers and replays
  ([edge-agent.md](edge-agent.md)), keeps detecting alarms, keeps its local
  notification channel, and serves its read-only fallback page.
- **Recovery is a restore.** Configuration is in Git and the server is
  designed to be killed and restarted ([ADR 0009](../decisions/0009-rust-for-the-server.md)).
  A second cheap box kept as a **cold or warm standby** — same binary,
  database replicated or restored from backup, switched over by a person —
  is the honest v1 answer, and at roughly $150 it is an affordable one.

What that does not give: automatic failover. Doing it correctly needs more
than two machines — PostgreSQL failover managers such as Patroni require a
consensus store with a quorum, so the minimum is **three** voters (the third
can be a small witness node), and two nodes alone cannot tell a dead peer
from a broken link. It also needs answers IRON has not written down: which
server is the single active Command Service, and how alarm state and the
command journal move with it. Automatic failover is *deferred* with its
trigger in [business/deferred.md](../business/deferred.md) and will get its
own spec rather than a paragraph here.

## Cloud (optional)

Same config, public IP, `ssl: true` (automatic Let's Encrypt). Use for remote
dashboards, multi-site management, or integrator-managed service. A cloud
instance can run as a read-only view against the plant's NATS/TimescaleDB —
it stores nothing.

Reference: Hetzner AX41 (€38/mo).

## Edge — the edge role in the OT zone

```yaml
servers:
  edge:
    hosts: ["192.168.10.5"]          # device in the OT/IT boundary
    cmd: iron server --role edge
    options: { network: host }       # direct OT network access
    areas: [reactor_01]                  # the areas this edge owns
    env:
      clear:
        IRON_EDGE_ID: edge_01
        NATS_URL: nats://192.168.1.100:4222
        IRON_CONFIG: /app/config
        IRON_BUFFER_PATH: /var/iron/buffer.db
```

Every area is owned by exactly one edge ([transport.md](transport.md)); the
edge polls the tags of its areas and executes their commands, and its broker
credentials are scoped to them ([security.md](security.md)).

```bash
iron deploy --target edge_01
# multi-arch image (ARM64 handled automatically) · restart in seconds (target)
# SQLite buffer preserved across restarts: a clean stop loses nothing, a power
# cut at most one sync interval, reported as a gap (edge-agent.md, Persistence)
```

For harsh environments, an alternative packaging — *deferred*
([business/deferred.md](../business/deferred.md)) — is an immutable firmware
image with A/B partition rollback (Yocto/Buildroot + RAUC or Mender-style
OTA) — see [guides/hardware.md](../guides/hardware.md). The `iron` binary is
static and has no runtime dependencies, which is what makes that packaging
cheap.

## Air-gapped installation

Many OT networks have no internet. The procedure is `docker save` → USB/SCP →
`docker load`; Kamal detects present images and skips the pull:

```bash
# machine with internet:
docker pull ghcr.io/getiron/iron:0.3.0 --platform linux/arm64
docker save ghcr.io/getiron/iron:0.3.0 | gzip > iron-arm64.tar.gz
# transfer, then on the device:
docker load < iron-arm64.tar.gz
```

There is one image, because there is one binary; the role is chosen by the
command line.

## Storage wear

The default deployment runs on small hardware, often a Raspberry Pi, and a
Pi boots from an SD card. Flash storage has a limited number of write
cycles, and a consumer card may have no protection against power loss.
IRON has no measurement of its own write volume or of any card's lifetime;
what follows is what drives the writes and which settings change them.

**What writes, and how often:**

| Writer | Commits | Volume grows with |
|---|---|---|
| Historian ([historian.md](historian.md)) | One durable transaction per batch the consumer takes (up to 512 messages) | Messages published |
| Historian maintenance | Rollups and retention deletes, in bounded batches | Tags × rollup widths; data past the retention horizon |
| Alarm journal ([ADR 0019](../decisions/0019-alarm-journal-store.md)) | Durable, with the intake batch that carries its entries | Alarm events and operator actions; append-only, nothing deleted in v1 |
| Notification queue ([notifications.md](notifications.md#delivery)) | Durable, once per notifier step that queued, sent, or escalated something | Annunciated alarms × recipients; rows are deleted once delivered |
| Edge buffer ([edge-agent.md](edge-agent.md#persistence)) | At most one per sync interval (`IRON_BUFFER_SYNC`, default 1s) | Messages not acknowledged within one interval — during an outage, every message, once in and once out |
| Process log ([above](#the-process-log)) | Wherever stderr goes (journald, the container runtime); journald batches its own writes | State changes, not samples: lines grow with connection changes and failures, bounded by the rate limit (`REQ-DEP-016`) |

**Messages published** are the volume driver for the historian: for each
tag, at most one sample per `scan_rate`, at least one per publish heartbeat
interval (default 60s) while the tag is read, and in between as many as
its value and quality change beyond the `deadband`
([edge-agent.md](edge-agent.md#deadband-filtering)). A wider deadband or a
slower `scan_rate` is therefore the strongest lever on write volume; the
heartbeat interval sets the floor. Each edge adds its system tags, which
publish when they change and at the heartbeat. SQLite writes whole pages
([page size, default 4096 bytes](https://www.sqlite.org/pragma.html#pragma_page_size))
to its write-ahead log and the same pages again when the log is
checkpointed into the database, so a small commit still writes at least a
page, and fewer, larger commits write less in total.

**The edge buffer with a healthy link** writes almost nothing per message:
a message acknowledged within the sync interval never reaches the disk, and
each interval commits one small record of the covered time. Raising
`IRON_BUFFER_SYNC` reduces commits proportionally and widens the window a
power cut can lose by the same amount; the loss is always reported as a gap
marker, never silent.

Guidance:

- For continuous operation, keep the data directory (`IRON_DATA_DIR`,
  `IRON_BUFFER_PATH`) on an SSD — a USB SSD on a Raspberry Pi 4 — or on
  industrial-grade flash with power-loss protection (eMMC, industrial SD).
  A consumer SD card is for evaluation.
- The durability IRON reports (`REQ-HIS-007`, `REQ-EDG-030`) assumes the
  storage honours `fsync`. Storage without power-loss protection may lose
  or damage data written shortly before a cut regardless; the edge then
  quarantines a damaged buffer and keeps acquiring (`REQ-EDG-033`), but
  what it held is not replayed.
- A small UPS that lets the host shut down turns a power cut into a clean
  stop: the edge commits its buffer and records the stop
  (`REQ-EDG-032`).
- Monitor what is written: `buffer.persistent`, `buffer.quarantined`, and
  `buffer.unavailable` are system tags of every edge, and `/metrics` reports storage commits per
  store ([operations.md](operations.md#observability)).

## Environment variables

`iron dev` needs none of these. Setting `NATS_URL` selects the NATS transport
binding; setting `DATABASE_URL` selects TimescaleDB. Unset, the process uses
in-process transport and SQLite.

### Roles `all` and `server`

| Variable | Required | Description |
|---|---|---|
| `IRON_SECRET_KEY` | when serving beyond localhost | Session/token signing secret — any long random string |
| `IRON_HOST` | when serving beyond localhost | Hostname for cookie security |
| `DATABASE_URL` | plant mode | PostgreSQL connection string; unset = SQLite in `IRON_DATA_DIR` |
| `NATS_URL` | plant mode | NATS server; unset = in-process transport |
| `IRON_CONFIG` | — | Path to the `config/` directory (default `./config`) |
| `IRON_DATA_DIR` | — | SQLite database, journal, buffer (default `/var/iron`) |
| `IRON_BUFFER_PATH` | — | Role `all`: the edge buffer (default `buffer.db` in the data directory) |
| `IRON_BUFFER_SYNC` | — | Edge buffer sync interval (default `1s`) — see [Storage wear](#storage-wear) |
| `IRON_TELEGRAM_TOKEN` | — | Alarm notification bot token ([notifications.md](notifications.md)); a secret, never in configuration |
| `IRON_PING_URL` | — | Dead-man's-switch URL pinged while IRON runs ([notifications.md](notifications.md#liveness-silence-is-not-all-clear)); a secret |
| `IRON_ADMIN_EMAIL` | — | Initial admin account on first boot |
| `IRON_LOG` | — | Process log level when `--log` is not given: `off`/`error`/`warn`/`info`/`debug`/`trace` ([The process log](#the-process-log)) |

### Role `edge`

| Variable | Required | Description |
|---|---|---|
| `IRON_EDGE_ID` | ✅ | This edge's identity; must match a target in `deploy.yml` |
| `NATS_URL` | ✅ | NATS server to connect to |
| `IRON_CONFIG` | — | Path to the `config/` directory (default `./config`) |
| `IRON_BUFFER_PATH` | — | SQLite buffer (default `/var/iron/buffer.db`) |
| `IRON_BUFFER_SYNC` | — | Buffer sync interval (default `1s`) — see [Storage wear](#storage-wear) |
| `IRON_LOG` | — | Process log level ([The process log](#the-process-log)) |

## Troubleshooting

```bash
kamal app logs --since 10m                      # container won't start
kamal accessory logs db --since 30m             # database issues
kamal app exec --host 192.168.10.5 "iron validate"     # source reachability from the edge: PLC answering? firewall?
kamal proxy logs                                # SSL: DNS pointing here? port 80 open?
```
