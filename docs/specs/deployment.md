---
status: draft
type: spec
depends-on: [architecture, cli, security, transport, config-lifecycle]
---

# Deployment

IRON runs on your hardware, in your network, under your control. A site is
**one binary and no services**: `iron server` runs acquisition, history,
alarms, and the dashboard in one process with SQLite stores and the
in-process transport. On a farm it is installed as a Debian package and
supervised by systemd ([ADR 0038](../decisions/0038-debian-package-and-systemd.md)).

```
Development   iron new && iron dev                the simulator, hot reload, the dashboard on :4000
Farm          apt install ./iron_<v>_<arch>.deb   iron server under systemd · Debian/Ubuntu · amd64, arm64
Plant, cloud  not built                           NATS JetStream + TimescaleDB on several hosts (deferred)
```

## The single-process role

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
- The process MUST hold the lock of `site.lock` in the data directory while
  it runs, and MUST refuse to start when another process holds it: a second
  site there, or a restore. The file also names the site, the config hash,
  and the buffer's path of the last run, which `iron backup` reads. On a
  file system without locks the process starts with a warning; when the lock
  cannot be taken for any other reason, it refuses to start. `REQ-DEP-028 integration`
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
  and no stop has begun — the signal the systemd watchdog reports
  (`REQ-DEP-021`). `REQ-DEP-020 integration`


## The clock

A board without a battery-backed RTC — a Raspberry Pi before the 5, or a
5 without its battery — boots with the clock its last shutdown left
(systemd-timesyncd restores it) or older, until NTP syncs; an offline
site may never sync. IRON keeps acquiring and alarming either way and
marks what it stamps meanwhile (`REQ-EDG-012`); an RTC is the hardware
answer ([guides/hardware.md](../guides/hardware.md); why:
[ADR 0040](../decisions/0040-an-untrusted-clock-and-a-full-disk.md)).

- On Linux, the process MUST treat the clock as trusted once
  `timedatectl show --property=NTPSynchronized --value` prints `yes` —
  the kernel's synchronized flag, which systemd-timesyncd and chrony both
  set — or once a `/sys/class/rtc/rtc*/hctosys` file reads `1`, the
  kernel having set the clock from that RTC at boot, and the same
  device's `since_epoch` reads 2026-01-01 or later: an RTC without its
  battery restarts near 1970 at power-on, so `hctosys` alone does not
  say the RTC kept its time. It checks at start
  and every 10 s until the clock is trusted, then keeps it trusted for
  the run. Where neither check can run — no `timedatectl`, not Linux —
  the clock's trust is unknown (`REQ-EDG-012`). `REQ-DEP-024 unit`
- The box's OS time zone is the site's: schedules run on it
  ([command-path.md](command-path.md#schedules)), so set it with
  `timedatectl set-timezone` when the box is installed.
- The unit is ordered after `time-set.target`, so the clock restored from
  the last shutdown is in place before the first sample, and not after
  `time-sync.target`: waiting for NTP would keep an offline site from
  ever starting.

## Local stores

Every role keeps its durable state in SQLite files: the historian, the
alarm journal, the command journal, the notification queue, the user
store ([security.md](security.md#users)), and the edge buffer. They are all
opened the same way ([ADR 0028](../decisions/0028-one-way-to-open-a-store.md)):

- Opening a store MUST create its file readable and writable by its owner
  only when the file is missing, and MUST NOT change the permissions of a
  file that exists (`REQ-DEP-004`). It MUST then apply the store's
  durability profile and refuse to open when SQLite does not confirm it:
  write-ahead logging with `synchronous=FULL` for every store. `REQ-DEP-006 integration`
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
  (`unreachable`: no TCP connection, no open serial port, or no S7, OPC UA,
  or MQTT session; `no-answer`: connected, no reply);
  a device exception, a refused S7 connection or address, an OPC UA status
  other than good, an MQTT device that is silent, offline, or not understood,
  a serial port that does not open, an RTU answer that is unreadable or late,
  noise that holds commands back, an undecodable value, and a unit id mismatch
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
  (`suppressed=N`); a payload in the line is no part of the key, and at most
  1024 keys are remembered per connection. While 1024 are less than 60 s old,
  a new one writes no line, and the connection's next line counts it. `REQ-DEP-016 unit`
- The log MUST print only IRON's own records: a record of a third-party
  library is dropped at every level, so no HTTP client, TLS, or SQLite
  library can print a request path, a header, or a secret into it
  (`REQ-NTF-020`, [security.md](security.md)). The log MUST NOT contain a
  sample's value, a poll's result, a request or response body, a secret,
  or an alarm transition. `REQ-DEP-017 integration`

## The installer

`packaging/install.sh` is the one-command way in. It downloads one file of a
release and installs the package on Debian and Ubuntu, or one program in
`~/.local/bin` anywhere else or with `--user`. `scripts/release-assets.py`
makes the files of a release from the packages, under names without a version.

- The installer MUST install nothing when the file does not match
  `SHA256SUMS`, when the system is older than the binary needs, or when a
  download fails, and MUST say which of these it was. It MUST
  change nothing when the installed package is newer, unless `--downgrade` asks
  for it: going back restores the older data. When a package stops halfway it
  says which version is in place. CI MUST run it against a
  local copy of the release in clean containers, both ways in, on every
  change. `REQ-DEP-025 ci`
- The files of a release MUST carry the licence texts of the crates and of the
  browser packages compiled into the binary. `REQ-DEP-026 ci`
- A tag `vVERSION` MUST produce a draft release only when it equals the
  version of the workspace. A person publishes the draft. `REQ-DEP-027 ci`

## The package

The package is built for amd64 and arm64 from the same source and
installs on Debian 12 or later and Ubuntu 22.04 or later
([ADR 0038](../decisions/0038-debian-package-and-systemd.md)). It is one
file, so an air-gapped site copies it like any other.

| Path | What | Owner |
|---|---|---|
| `/usr/bin/iron` | the binary — `iron server`, the CLI, `iron agent mcp` | package |
| `/usr/lib/systemd/system/iron.service` | the unit; change it with `systemctl edit iron` | package |
| `/usr/lib/sysusers.d/iron.conf` | the `iron` system user, a member of `dialout` for serial ports | package |
| `/etc/iron/project` | the project: a link to (or the) directory holding `config/` | operator |
| `/var/lib/iron` | the data directory: every store, `auth.db`, `tls/` | `iron`, `0700` |
| `/var/backups/iron` | the copy taken before the last upgrade; a file made by `iron backup` here is kept | root, `0700` |

- CI MUST build the package for amd64 and arm64 on every change, and
  install it on amd64 to run [the smoke test](../../scripts/deb-smoke.py):
  install, start, watchdog restart, upgrade, rollback, and purge. `REQ-DEP-022 ci`
- Installing the package MUST create the `iron` system user and enable
  the unit the first time, without needing a running systemd; an upgrade
  or a reinstall keeps a unit the operator disabled. The unit MUST run `iron server --project /etc/iron/project`
  as `iron` with the data directory `/var/lib/iron` (`0700`, owned by
  `iron`), start only when `/etc/iron/project/config` exists, restart
  5 s after any failure, the watchdog's included, with no start limit,
  so an unattended site recovers once the cause clears, and log to the
  journal (`REQ-DEP-013`), ordered after `time-set.target`
  ([The clock](#the-clock)). Removing or purging the package MUST keep
  `/var/lib/iron` and `/var/backups/iron`: they hold plant data. `REQ-DEP-023 ci`
- Under systemd (`NOTIFY_SOCKET` set), `iron server` MUST send `READY=1`
  once the site has started, with `STATUS=site <site> version <version>
  config <first 8 of the configuration hash> listening on <address>` —
  what `systemctl status iron` shows — and, when `WATCHDOG_USEC` is set
  for its process, `WATCHDOG=1` every half of that interval only while
  `REQ-DEP-020`'s signal holds, then `STOPPING=1` once it drops, so a
  hung process is killed and restarted and an ordered stop is bounded by
  `TimeoutStopSec` (90 s, above the 85 s of `REQ-DEP-018`), not by the
  watchdog. Without `NOTIFY_SOCKET` it sends nothing. `REQ-DEP-021 unit`

Installing a site:

```bash
sudo apt install ./iron_<version>_amd64.deb
sudo git clone <your project> /srv/iron/greenhouse      # the directory name is the site id
sudo ln -s /srv/iron/greenhouse /etc/iron/project
sudo systemctl start iron
systemctl status iron                                    # Status: "site greenhouse version … config 1a2b3c4d …"
```

A configuration change is a `git pull` in the project and `sudo systemctl
restart iron` ([config-lifecycle.md](config-lifecycle.md)). The listener
is on loopback by default; `--listen` off loopback serves HTTPS only
([security.md](security.md#the-listener-and-tls)). Options go in a
drop-in, `sudo systemctl edit iron`. Commands that act on the data
directory run as its owner: `sudo -u iron IRON_DATA_DIR=/var/lib/iron iron …`.

## Upgrades and rollback

A binary that migrates a store forward leaves a file the previous binary
refuses (`REQ-DEP-008`). Rolling the binary back alone therefore cannot
work; rolling it back together with the stores it migrated does.

```bash
sudo apt install ./iron_<new>_amd64.deb                          # stops iron, copies /var/lib/iron, starts the new one
sudo apt install --allow-downgrades ./iron_<previous>_amd64.deb  # rollback: the previous package and its copy
```

- Before a package of a higher version is unpacked, the upgrade MUST
  stop the service and copy `/var/lib/iron` whole to
  `/var/backups/iron/<previous version>/`, recording when, and keep only
  that copy and the directories set aside below, removing older copies
  only once the new one is in place. When the copy fails, or the free
  space is not enough for it, which is checked before the service stops,
  the upgrade MUST be refused and the previous version stays installed
  and running. `REQ-DEP-010 ci`
- Installing a lower version MUST restore the copy taken before the
  upgrade from that version, and MUST be refused, the newer version
  staying installed and running, when there is none: the previous
  binary never starts on a store a newer binary migrated. Before it acts
  it states when the copy was taken; what the newer version wrote since
  is moved to `/var/backups/iron/discarded-<newer version>-<time>/`,
  never deleted. `REQ-DEP-011 ci`
- A binary was to report the schema version of each store, so that a
  deploy copied only the stores an upgrade migrates. The package copies
  every store at every upgrade instead, so nothing needs the report. `REQ-DEP-012 integration retired`

Rollback goes back one upgrade and needs the previous `.deb`: keep the
file you installed. An upgrade needs free space for the copy, about the
size of `/var/lib/iron`, next to the copy it replaces.

## Development

`iron dev` is the single-process role plus the simulator plus hot reload
([cli.md](cli.md)). It needs nothing installed but the `iron` binary — no
Docker, no Windows-vs-Linux difference, no services. This is the five-minute
path and it is the acceptance test of every release. Its history and alarm
state go to `.iron/` inside the project, never to the production data
directory (`REQ-CLI-007`).

## Why local-first

- **Data sovereignty** — sensor data, alarms, and history stay inside the plant
- **No internet dependency** — the plant keeps running if the uplink dies
- **Regulatory** — some industries prohibit operational data leaving the facility
- A $150 mini-PC or an existing office PC is a fully capable IRON server for
  most plants (sizing: [guides/hardware.md](../guides/hardware.md))

## Plant and cloud tiers (not built)

A site that outgrows one host — remote edges in the OT zone, more than
~2,000 tags (a **target**, unmeasured) — would run the same binary with
NATS JetStream ([ADR 0003](../decisions/0003-nats-jetstream.md)) and
TimescaleDB ([ADR 0004](../decisions/0004-timescaledb.md)) behind the
[transport](transport.md) and [storage](historian.md) contracts, deployed
over SSH as the package; a cloud instance would be a read-only view of
it. None of it is built: it is deferred with its trigger, as are split
roles and firmware images, in [business/deferred.md](../business/deferred.md).

- The configuration format is byte-identical between modes. `iron validate`
  output for a project MUST NOT depend on the mode. `REQ-DEP-001 integration pending`
- Migrations were to be backwards-compatible with the running version, so
  that a container swap could run the old and the new side by side.
  Migrations are forward-only and an upgrade is undone by restoring the
  copy (`REQ-DEP-010`, `REQ-DEP-011`). `REQ-DEP-002 integration retired`

## When the server dies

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
| Process log ([above](#the-process-log)) | Wherever stderr goes — the journal under the unit; journald batches its own writes | State changes, not samples: lines grow with connection changes and failures, bounded by the rate limit (`REQ-DEP-016`) |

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

`iron dev` needs none of these; the unit sets `IRON_DATA_DIR`.

| Variable | Description |
|---|---|
| `IRON_DATA_DIR` | The data directory when `--data-dir` is not given (default `/var/iron`; `/var/lib/iron` under the unit) |
| `IRON_BUFFER_PATH` | The edge buffer (default `buffer.db` in the data directory) |
| `IRON_BUFFER_SYNC` | Edge buffer sync interval (default `1s`) — see [Storage wear](#storage-wear) |
| `IRON_OPCUA_PASSWORD_<ALIAS>` | Password of an OPC UA connection's `user` ([protocol-drivers.md](protocol-drivers.md#opc-ua)); a secret, never in configuration |
| `IRON_MQTT_PASSWORD_<ALIAS>` | Password of an MQTT connection's `user` ([protocol-drivers.md](protocol-drivers.md#mqtt)); a secret, never in configuration |
| `IRON_TELEGRAM_TOKEN` | Alarm notification bot token ([notifications.md](notifications.md)); a secret, never in configuration |
| `IRON_PING_URL` | Dead-man's-switch URL pinged while IRON runs ([notifications.md](notifications.md#liveness-silence-is-not-all-clear)); a secret |
| `IRON_LOG` | Process log level when `--log` is not given: `off`/`error`/`warn`/`info`/`debug`/`trace` ([The process log](#the-process-log)) |

A secret goes in a drop-in, never in the project: `sudo systemctl edit
iron`, then `Environment=IRON_TELEGRAM_TOKEN=…` under `[Service]`.

## Troubleshooting

```bash
systemctl status iron                       # running? which version and configuration? the last lines of the log
journalctl -u iron --since -1h              # the process log (guides/reading-the-logs.md)
journalctl -u iron -g 'Watchdog|stopped'    # restarts: by the watchdog, or a subsystem that ended
sudo -u iron iron validate /etc/iron/project
```
