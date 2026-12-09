---
status: proposed
type: decision
---

# ADR 0038 — A Debian package and a systemd unit for a farm site

## Context

[ADR 0006](0006-kamal-for-deployment.md) chose Kamal 2 — SSH, Docker, a
registry — and named its own revisit trigger: the first deployment of the
single binary to real hardware. That deployment is now the goal: a farm
installs, upgrades, and rolls back IRON on one Debian or Ubuntu box, often
without internet. What runs is one binary with no runtime dependency
beyond glibc; Docker, a registry, and Ruby on the workstation would be
three moving parts to ship one file. Stores migrate forward only
([ADR 0028](0028-one-way-to-open-a-store.md)), so a rollback needs the
stores as they were, not only the previous binary. The site already keeps
an `alive` signal for a watchdog ([ADR 0034](0034-one-subsystem-contract.md)).

## Decision

- **A `.deb` with the plain Debian layout** — `/usr/bin/iron`, a systemd
  unit, a `sysusers.d` entry for the `iron` system user, `/var/lib/iron`
  as the data directory — built by `scripts/package-deb.py` with
  `dpkg-deb` for amd64 and arm64 on every change
  ([deployment.md](../specs/deployment.md#the-package)).
- **systemd supervises**: `Type=notify`, `WatchdogSec=30s`,
  `Restart=on-failure`, logs to the journal. `iron server` speaks the
  `sd_notify` datagram protocol itself (`systemd.rs`, about 100 lines):
  `READY=1` with a status naming the site, version, and configuration
  hash; `WATCHDOG=1` only while `alive` holds; `STOPPING=1` when it ends,
  which hands the ordered stop to `TimeoutStopSec` instead of the watchdog.
- **Rollback is the previous package plus the copy.** The maintainer
  script copies `/var/lib/iron` before every upgrade, with the service
  stopped, and restores that copy when the previous version is installed
  again; what the newer version wrote is moved aside, never deleted.
- **The project is a directory the operator links** at `/etc/iron/project`;
  the unit does not start until it exists.
- Kamal 2, NATS, and TimescaleDB stay the candidate for a plant tier,
  which is not built ([deferred.md](../business/deferred.md)).

## Alternatives

- **Kamal 2 / Docker** (ADR 0006) — a daemon, a registry, and an image
  pipeline for one static file; air-gapped needs `docker save`.
- **`/opt/iron/releases/<version>` with a `current` symlink** — rollback
  without the old `.deb`, but dpkg does not own the releases, so removal,
  file conflicts, and cleanup become ours.
- **`cargo-deb`** — one more tool to pin and install in CI for what
  `dpkg-deb` and 120 lines of Python do in view.
- **The `sd-notify` or `libsystemd` crates** — a dependency for a
  three-message protocol over one Unix datagram.
- **Copy only the stores an upgrade migrates** — smaller copies, but the
  binary would have to report schema versions (`REQ-DEP-012`, retired) and
  the copy's correctness would hang on that report.

## Trade-offs

- An upgrade needs free space for a full copy of `/var/lib/iron`, and
  takes as long as the copy; the historian dominates both.
- Rollback goes back one upgrade only, and needs the previous `.deb`.
- Only Debian and Ubuntu with systemd; no RPM, no other init.
- The watchdog sees a stalled runtime or a stopped site, not one
  subsystem stuck inside a still-running runtime.

## Revisit when

- A site's historian is too large to copy at every upgrade.
- A site outgrows one host: the plant tier's trigger fires.
- `iron deploy` is built: it installs the same package over SSH.
- A subsystem hangs while the site stays `alive` (ADR 0034's trigger).
