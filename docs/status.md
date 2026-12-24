# What Works Today, and What Does Not

The short version is in the [README](../README.md#ironed-and-still-wrinkled).
Everything marked built is tested in CI on simulated sources and software
servers; none of it has run on a real PLC or a real site.

| Area | State |
|---|---|
| `iron new`, `dev`, `validate`, `test --sim`, `explain`, `generate`, `edit`, `review`, `probe`, `site`, `user`, `token`, `package`, `plc`, `agent mcp` | Built |
| Modbus TCP polling, scaling, quality, deadband, a disk buffer across restarts | Built; tested against an in-process device and the simulator |
| Historian (SQLite), ISA-18.2 alarm journal, Telegram notifications with escalation | Built; Telegram tested against a fake Bot API, the real bot is a [manual check](guides/telegram-notifications.md) |
| Command path: checks, append-only journal, read-back confirmation, rules, schedules, manual mode | Built |
| Logins, four roles, sessions, HTTPS off loopback | Built |
| `iron backup` of a running site, `iron restore` in one step | Built; tried with kills, full disks, and damaged files on x86_64, never on an SD card or after a real disk failure ([guide](guides/backup.md)) |
| Installation with one command | Built; CI runs it on x86_64 against a local copy of the release, in Debian, Ubuntu, and Fedora containers; not tried on ARM |
| `.deb` for amd64 | Built; install, watchdog, backup, restore, upgrade, and rollback tested in CI |
| `.deb` for arm64 (Raspberry Pi) | Package built in CI; not yet installed on ARM hardware |
| Control-room shell: top bar, alarm banner and summary, uPlot trends, faceplate, light and dark | Built; browser tests run in CI on simulated sources ([visual-system.md](specs/visual-system.md#the-shell-and-its-screens)) |
| Mimic editor under `iron dev`: binding table, Objects palette, undo that restores the file byte for byte | Built, for the engineer role under `iron dev` only; its edits go through the core edit operations into the mimic's SVG file ([visual-system.md § layer 3](specs/visual-system.md#layer-3--visual-editor), [editor-ux.md](vision/editor-ux.md)) |
| Standard symbol library and the design system it is drawn on | Built ([symbols](specs/visual-system.md#the-standard-symbol-library), [design system](vision/editor-ux.md#the-design-system)) |
| Device types: one YAML file describes a pump, one line creates each instance; parameters, inheritance, overrides, six starter types | Built ([device-types.md](specs/device-types.md)); no diff of the effective configuration yet |
| Packages: a device type with its screen, PLC block, and tests, installed from a Git repository or a directory into the project's own Git; no registry | Built, with one example package; tested on local repositories only ([packages.md](specs/packages.md), [guide](guides/packages.md)) |
| Dashboards from YAML: a list of widgets per screen, one screen per device type, faceplates, command buttons behind the confirm step | Built, tested on simulated sources ([visual-system.md](specs/visual-system.md#custom-dashboards)); no gauges, bars, or tables yet |
| Editor: device-type instances, pipes that route themselves, the tag table, a changes view against Git HEAD | Not built ([editor.md § progress](vision/editor.md#phase-1--progress)) |
| Editor: any test by an automation engineer, measurements on a tablet | Not done; the frame-time and release-to-ready numbers are targets ([editor.md](vision/editor.md#phase-1--progress)) |
| A real PLC or a real site | Not yet: no run against real hardware |
| Long unattended run | 24 hours passed in an x86_64 VM ([measured](#measured)); no 72 h run has passed yet |
| Performance and scale | 2,000 tags that all change every second, on a laptop ([measured](#measured)). The design **target** is 100,000 tags ([architecture.md § scaling design](specs/architecture.md#scaling-design)), and every number in the specs is a **target** |
| Siemens S7 driver: DB, M, I, Q addresses, commands with read-back | Built; tested against a Snap7 server, not yet against a PLC ([spec](specs/protocol-drivers.md#siemens-s7)) |
| OPC UA client: subscriptions, commands, encryption with a pinned certificate | Built; tested against two software servers, not yet against a PLC ([spec](specs/protocol-drivers.md#opc-ua)) |
| MQTT client: sensors and gateways through the site's broker, silent devices found out, commands confirmed by feedback | Built; tested against Mosquitto, not yet with a real device ([spec](specs/protocol-drivers.md#mqtt)) |
| Modbus RTU: many devices on one RS-485 port, or RTU over TCP | Built; tested on pseudo-terminals and against diagslave, not yet on a real RS-485 bus ([spec](specs/protocol-drivers.md#modbus-rtu)) |
| EtherNet/IP driver | Not built |
| `iron deploy`, `iron field`, `iron diff` | Specified, not built |
| Plant tier (remote edges, NATS JetStream, TimescaleDB) and cloud instance | Not built — [deferred](business/deferred.md) with the trigger that brings each back |
| PLC logic in Structured Text | Checked with the tags and executed in `iron test --sim`; never run on a real PLC — [plc-logic.md](specs/plc-logic.md) |
| PLC runtime | Exploration only, not committed scope — [plc-runtime.md](specs/plc-runtime.md) |

## Measured

Measured on 24 and 25 December 2026 with release builds of `main`: the 24 hours at
`24299550`, the rest at `1a5ec2b2`. Data handling did not change between the two
or after them. These numbers describe this one computer: an Intel Core i7-1185G7 laptop with an SSD. Nothing
was measured on a Raspberry Pi or an SD card, where writing to disk is slower.

**24 hours.** The `.deb` ran the greenhouse template on the simulator, in a Debian
13 VM with 2 processors and 2 GB of memory: all 289 samples complete, no restart,
no error in the log, no gap in the history, 290 commands of the rule confirmed.
That is a small project, not a load test. The data the program keeps in memory
stayed between 7.5 and 8.1 MiB for the last 8 hours.

**How many tags.** Our own Modbus TCP devices, 1,000 tags each, every value
different every second and all of them stored. The history of about 200 tags was
then compared with what the devices had sent.

| Values stored per second | Time | Missing or wrong in the history | Processor, of one core | Memory | Latest value on the screen is late by, at worst |
|---|---|---|---|---|---|
| 500 | 1 hour | none | 1 % | 41 MiB | 1.5 s |
| **2,000** | 41 minutes | **none** | 6 % | 72 MiB | 5.7 s |
| 5,000 | 40 minutes | 0.13 % missing, with gap markers in the history of every tag compared | 17 % | 122 MiB | 24 s |

**Stay at or below 2,000 changing values per second.** A tag that does not change
is read but not stored again each time, so a site can have more tags than that. The limit is not
the processor: once a minute the server computes averages, and new values wait
until it is done. Above the limit they wait too long, and some are dropped. An
alarm is also shown late by that wait.

**Sudden stops.** The server was killed 20 times while it stored 500 values per
second, 1.5 to 5 seconds after each start. In the history of 100 of the 500 tags
no value was wrong and no hole was longer than 2.5 seconds, and every database
was intact. A real power cut has not been tried.

What comes next, and why in that order: [roadmap](business/roadmap.md).
