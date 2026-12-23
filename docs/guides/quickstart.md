---
status: draft
type: guide
---

# Quickstart: from Nothing to a Live Greenhouse Dashboard

Install IRON, scaffold the greenhouse, watch it run on the simulator, then
run it as a service with a login. No device is needed until the last step,
and no step here talks to one.

**Verified:** every command below was run in order on a clean Debian 13
cloud VM (QEMU/KVM, x86_64), with the `.deb` of `main` at `e1c530c` installed
by hand; CI runs the installer of step 1 against a local copy of a release. The
dashboard of step 3 and the login page of step 5 were opened in a browser
through the SSH tunnel; step 4 pointed both nodes at `127.0.0.1`, where no
device listens. Not part of that run: building from source, arm64, and
the "things to try" of step 3.

## 1. Install

On Debian 12+ or Ubuntu 22.04+ (amd64 or arm64), with curl and Git installed.
Error 404 means that no [release](https://github.com/andreiyurik/iron-concept/releases)
is published yet:

```bash
curl -fsSL https://github.com/andreiyurik/iron-concept/releases/latest/download/install.sh | sh
iron version
```

The package installs the binary and a systemd unit that stays idle until
step 5 ([deployment.md](../specs/deployment.md#the-package)). To build
it instead, see [your first project](first-project.md#1-install).

## 2. Make a project

```bash
iron new greenhouse --template greenhouse
cd greenhouse
iron validate        # ✅ 15 tags, 2 commands — valid
iron test --sim      # ✅ frost_night
```

What the files are: [examples/greenhouse](../../examples/greenhouse/README.md).
What `validate` checks: [cli.md](../specs/cli.md).

## 3. Watch it live

```bash
iron dev
```

Open <http://127.0.0.1:4000>. On a remote box, tunnel first —
`ssh -L 4000:127.0.0.1:4000 you@box` — and open the same address
locally. `iron dev` reads only the simulator and needs no login on
loopback ([security.md](../specs/security.md)).

Things to try:

- Watch `zone_1.air_temperature` wander; above 28 °C the rule `zone_1_hot`
  opens the vent to 50 % and the command appears in the journal
  ([command-path.md](../specs/command-path.md#rules-the-automatic-operator)).
- Save an edit to `config/tags/zone_1.yaml` — the dashboard reloads;
  a broken edit is refused with a diagnostic and the old configuration
  keeps running.
- Send the vent a setpoint by hand, or take the rule into manual.

Stop with Ctrl-C.

## 4. Point it at your devices

Set the node addresses in `config/connections.yaml`
([protocol-drivers.md](../specs/protocol-drivers.md)). Until a device
answers, its tags read `BAD`.
Choosing hardware: [hardware.md](hardware.md).

## 5. Run it as the site's service, with a login

```bash
sudo mkdir -p /srv/iron/greenhouse
sudo cp -r config /srv/iron/greenhouse/
sudo ln -s /srv/iron/greenhouse /etc/iron/project
sudo systemctl start iron
systemctl status iron                     # Status: "site greenhouse version … config …"
sudo -u iron IRON_DATA_DIR=/var/lib/iron iron user add admin --role admin
```

Open <http://127.0.0.1:4000> (through the tunnel) and log in as `admin`.
A site keeps its project in Git and updates it the way
[deployment.md](../specs/deployment.md#the-package) describes; users and
roles are in [security.md](../specs/security.md); the log is read as in
[reading-the-logs.md](reading-the-logs.md). Several people or an agent work on it:
[share-a-site.md](share-a-site.md).
Save its data on another disk: [backup.md](backup.md).
