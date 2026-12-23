---
status: draft
type: guide
---

# Reading the Logs

What to look at when a site under systemd misbehaves. What the process
log promises is specified in
[deployment.md](../specs/deployment.md#the-process-log); why it looks
the way it does, in [ADR 0032](../decisions/0032-process-log.md).

Three places, three questions:

- **Is it healthy now, and was it yesterday?** The `_iron.*` system tags,
  on the dashboard and in history: `_iron.local.connections.<alias>.online`,
  `_iron.local.buffer.persistent`, `_iron.notify.*`. An alarm cannot
  be set on them yet.
- **What went wrong, and why?** The process log, below.
- **Who did what?** The alarm journal (acknowledge, shelve) and the command
  journal. The log is not the audit trail.

## The commands

```bash
journalctl -u iron -b                 # everything since boot
journalctl -u iron -p warning         # only warnings and errors
journalctl -u iron -f                 # follow
journalctl -u iron --since "1 hour ago" | grep 'connection '
systemctl edit iron                   # add Environment=IRON_LOG=debug, then restart
```

The unit name is whatever your unit file is called. Every line is one
event: `<level> <subsystem>: <event> key=value …`. journald adds the time
and filters by level (`-p`), because IRON marks each line with its syslog
priority. Outside journald — `iron dev` in a terminal, a redirect to a
file — the lines have no timestamp; pipe through `ts` if you need one.

`iron server` logs from `info`; `iron dev` from `warn`, because its
terminal output already tells you about starts and reloads. Change it
with `--log debug` or `IRON_LOG=debug`. Third-party libraries never print
into this log, at any level — so a bot token cannot leak through it.

## An excerpt

`iron dev --log info` on the greenhouse template under systemd, with one
saved change, one invalid save, and one fix — trimmed; the `✅`, `↻`, and
`❌` lines are `iron dev`'s own output on stdout:

```
iron[2850760]: info sqlite: store created path=./.iron/historian.db profile=record schema=1
iron[2850760]: info sqlite: store created path=./.iron/alarms.db profile=record schema=1
iron[2850760]: info sqlite: store created path=./.iron/buffer.db profile=buffer schema=1
iron[2850760]: info runtime: site started site=gh version=0.0.0 config=f1e8825e tags=15 connections=2 alarms=16 sources=simulator data_dir=./.iron listen=127.0.0.1:42585 notifications=off
iron[2850760]: ✅ gh serving http://127.0.0.1:42585 — data in ./.iron
iron[2850760]: info runtime: site stopping reason=reload
iron[2850760]: info runtime: site stopped
iron[2850760]: info runtime: site started site=gh version=0.0.0 config=63b28fbb tags=15 connections=2 alarms=16 sources=simulator data_dir=./.iron listen=127.0.0.1:42585 notifications=off
iron[2850760]: info runtime: configuration applied generation=2 took_ms=11
iron[2850760]: ↻ applied configuration 2 in 11 ms
iron[2850760]: info runtime: configuration not applied errors=1; the site keeps the last valid configuration
iron[2850760]: ❌ not applied — the site keeps running the last valid configuration
iron[2850760]: info runtime: configuration files match the running configuration again
iron[2850760]: info runtime: shutdown requested signal=SIGTERM
iron[2850760]: info runtime: site stopping reason=shutdown
iron[2850760]: info runtime: site stopped
```

And `iron server` with both controllers pointed at a closed port, filtered
to warnings:

```
$ journalctl -u iron -p warning -o cat
warn edge: connection down alias=gh_node_1 target=127.0.0.1:15020 cause=unreachable
warn edge: connection down alias=gh_node_2 target=127.0.0.1:15020 cause=unreachable
```

## What the lines mean

| Line | What to do |
|---|---|
| `connection down … cause=unreachable` | No TCP connection to `target`: the device is off, the IP or port is wrong, or a firewall is in the way. One line per outage, however many retries. |
| `connection down … cause=no-answer` | Connected, but no reply within the connection's `timeout`: wrong `unit`, a gateway with nothing behind it, or a timeout too short for the link. |
| `connection up … changes=14` | The connection is flapping: 14 changes since the last line. Check cabling or Wi-Fi; the `online` system tag in history has every change. |
| `server certificate not trusted … sha256=…` | The OPC UA server's certificate is not the one in `config/connections.yaml`. Compare the fingerprint with the one the server itself shows; if they match, write it as `server_certificate`. If you changed nothing, find out why it changed first |
| `opc ua connection refused … status=…` | The server ended the attempt. `BadUserAccessDenied` or `BadIdentityTokenRejected`: the user or the password. `BadSecurityChecksFailed` or `BadCertificateUntrusted`: tell the server to trust the file named in `client_certificate` |
| `opc ua server offers no matching endpoint … offered=…` | Choose a `security` the server offers, or enable the wanted one on the server |
| `opc ua subscription is dead …` | The server stopped sending while its connection stayed open; the tags go stale and IRON connects again |
| `opc ua node status … status=…` | The server reports a node as not good. `BadNodeIdUnknown`: the node id in the tag's `source` is wrong, or the PLC program is not loaded |
| `mqtt topic silent … max_age=10m` | The broker is fine, but nothing came on this topic for that long: the device is dead, the topic is misspelled, or the broker's access list hides it (Mosquitto does not say so). If the device is simply slow, raise `max_age` |
| `mqtt payload not understood … cause=… payload=…` | The topic carries something else than the tag expects. Add `field=` for JSON, or `true=` and `false=` with the device's own words |
| `mqtt device offline … topic=…` | The device's last will says it left: power or Wi-Fi |
| `mqtt availability topic has said nothing …` | The `availability` topic in the tag's `source` is wrong, or the device does not retain it |
| `mqtt connection refused … step=…` | `tcp`: address, port, or firewall. `tls`: the broker's listener is not TLS. `login`: user, password, or `client_id` |
| `mqtt connection closed by the broker … client_id=…` | If it repeats, another client uses the same `client_id`: remove the field to get a unique one |
| `device exception … code=2 suppressed=599` | The device refuses an address (code 2, illegal data address) — the tag's register is wrong for this device. Logged once a minute while it repeats. |
| `serial port not opened … port=/dev/ttyUSB0 error=… hint=…` | The hint names the cure: the `dialout` group, an adapter that is not plugged in, or another program on the port. |
| `answer after the timeout … unit=3 answered_within=800ms timeout=200ms hint=…` | The device answers, but slower than `timeout`, so its values are not used. Raise the connection's `timeout` to `answered_within`. |
| `noise before every answer … hint=…` | Junk on the RS-485 line hides whether the adapter echoes, so commands are refused as `line_noisy` while values still arrive. Check the bias and termination resistors, the wiring, and the adapter. |
| `unreadable answer … unit=3 hint=…` | Bytes arrive but form no valid RTU frame: wrong `baud`, `parity`, or `stop_bits`, two devices with one unit id, or wiring and termination. |
| `s7 connection refused … rack=0 slot=2 hint=…` | The PLC is reachable but gave no session: usually the wrong `cpu` or `slot` in `config/connections.yaml`. |
| `s7 address refused … address=DB10.DBD4 code=0x05 points=3 hint=…` | The CPU refuses this address, and `points` tags of that area in the same answer. The hint names the usual cause: PUT/GET not permitted, `Optimized block access` still set, or a block that is missing or shorter. |
| `edge buffer store was unreadable and was quarantined moved_to=…` | The buffer file was damaged and set aside; acquisition goes on. Look at the disk. |
| `store migrated … from=1 to=2` | A new binary upgraded a store; rolling back needs the copy from before ([deployment.md](../specs/deployment.md#upgrades-and-rollback)). |
| `historian maintenance failed …`, `notifications: …` | A subsystem fails while the site keeps running; a line follows when it works again. |
| `error runtime: panic thread=… at=…` | A bug in IRON. Report it with the line. |
| `subsystem stopped unasked; stopping the site subsystem=… reason=…` | A part of the site died, so the whole site stops and exits with status 2; systemd starts it again ([deployment.md](../specs/deployment.md#the-single-process-role)). The lines just above usually say why. |
| `subsystem failed while stopping subsystem=… reason=…` | A part of the site failed on its way down, for example its last write; the site still stops and exits with status 2. |
| `subsystem did not stop within its grace and was cut off subsystem=…` | A stop took longer than its bound; the part was cut off so the stop could finish. |
