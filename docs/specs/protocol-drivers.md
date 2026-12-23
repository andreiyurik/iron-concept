---
status: draft
type: spec
depends-on: [tag-model, edge-agent, read-write-separation]
---

# Protocol Drivers

How the edge agent talks to field devices: connection parameters, protocol
addressing, how polls are grouped, and what happens when a device misbehaves.

> **Scope.** Modbus TCP and RTU, Siemens S7, OPC UA, MQTT, and the built-in simulator. The driver
> contract and supervision rules apply to every driver; the section for
> another protocol is added when its driver is implemented, not ahead of it.

## The driver contract

A driver turns one *connection* and a set of *points* into samples. The
contract has two acquisition modes, because field protocols come in two
kinds and a contract shaped by the first would not fit the second:

| Mode | The driver | Protocols |
|---|---|---|
| **Polled** | Reads points when the agent asks | Modbus, S7, direct I/O |
| **Subscribed** | Registers points once; the device or broker pushes changes | OPC-UA, MQTT |

Everything after acquisition is identical for both: conversion, quality,
derived tags, deadband, alarms. For a subscribed point:

- `scan_rate` is the sampling interval requested from the device, not a
  polling period.
- While the subscription is known to be alive, the driver MUST hand every
  point's last outcome to the agent again each `scan_rate`, stamped with the
  agent's clock, so alarm delays, heartbeats, and derived tags behave as
  they do for a polled tag; a point that has never reported is a missed
  scan (over MQTT it is silent, `REQ-DRV-069`). When the subscription is dead
  or its session ends, no held value is handed over again. A server stays
  silent about a node that is back at the value it reported last, so after
  a read of an OPC UA node that differs from its last notified value the
  driver reads it again each `scan_rate`, until they agree or the server
  reports a change. `REQ-DRV-040 unit`
- A pushed value MUST be stamped with the agent's clock less the value's
  age: the device's time of sending minus its time of sampling, both read
  from the device's own clock, so a wrong device clock cannot shift
  history. The age counts for at most one `scan_rate` — an older value is
  unchanged, not late — and a stamp never precedes the point's previous
  one. Without device times the age is zero. `REQ-DRV-042 unit`
- The driver MUST detect a dead subscription through the protocol's own
  keep-alive and report it; silence alone is not evidence that a value is
  unchanged. An OPC UA server may stay silent for one publishing interval
  more than the keep-alive count it granted; twice that, plus `timeout`, is a
  dead subscription. A server that may stay silent for more than 10 s is read
  whole after every 10 s without a message, so a subscription
  that has gone silent hides a change for about 10 s plus `timeout` at most; no
  answer ends the connection.
  A connection given up is closed and reopened, and its points
  are unreachable at once, however the session ended. `REQ-DRV-012 integration`
- The polling rules below do not apply; the supervision rules do.

- A driver exposes two separate capabilities: a **read handle** used by the
  polling engine and a **write handle** used only by the command executor.
  The polling engine never holds a write handle
  ([read-write-separation.md](read-write-separation.md)).
- A driver returns raw values and a per-point outcome: a value
  (which the device may mark uncertain), a protocol exception or refusal, a timeout (no valid answer), unreachable (no connection), silent (a device
  behind a broker says nothing), or undecodable (an answer that cannot be decoded as the tag `type`).
  Conversion to engineering units, quality assignment, and deadband are
  `iron-domain` logic applied by the agent, not by the driver — so every
  driver gets identical semantics.
- The simulator is a driver (`sim://`) behind the same contract.

A protocol is one module in `iron-config` (address grammar, connection
fields, their checks) and one in `iron-drivers` (reading, and the write
handle), each registered in one place; the validator, the plan, and the
agent name no protocol, while `iron probe` is Modbus-only
([ADR 0050](../decisions/0050-industrial-protocols-and-the-driver-seam.md)).

## Connections

A source URI names a host. The host is either an alias defined in
`config/connections.yaml` or a literal hostname or IP address.

```yaml
# config/connections.yaml — optional
plc_01:
  host: 192.168.10.20
  port: 502            # default 502
  unit: 1              # Modbus unit id (0–255), default 1
  order: ABCD          # byte order of 32- and 64-bit values, default ABCD
  timeout: 1s          # per request, default 1s
  retries: 1           # per request before the read counts as failed, default 1
  max_block: 125       # registers per read request, default 125
  max_gap: 0           # unrequested registers a block may read across, default 0
  concurrency: 1       # simultaneous requests on this connection, default 1
  evidence: { document: "PLC-01 Modbus map", at: "p. 3" }   # optional, see config-lifecycle.md
```

- `connections.yaml` is optional. A source with a literal host uses the
  defaults above. A project containing only `config/tags/` stays complete
  ([cli.md](cli.md), the complexity budget).
- An alias makes an address change a one-line diff and is the only place
  device-wide protocol parameters live.
- `iron validate` MUST reject an alias that is used but not defined when a
  `connections.yaml` exists and the name is not a syntactically valid
  hostname or IP address (`IRON-E066`). `REQ-DRV-001 unit`
- A connection speaks the protocol of the addresses that name it, so no
  field repeats it. `iron validate` MUST reject a host or alias used by the
  addresses of two protocols (`IRON-E120`), and a field that does not apply
  to the connection's protocol (`IRON-E121`). A connection nothing uses is
  checked as the first protocol its fields fit. `REQ-DRV-041 unit`
- A `host`, in `connections.yaml` or in an address, MUST be one name or one IP
  address: letters, digits, `-`, `_`, and dots, or an IPv6 address without
  brackets in `host:`. `iron validate` MUST reject anything else, such as
  `10.0.0.1:1883` or `10.0.0.300` (`IRON-E134`), and say where a port goes.
  `REQ-DRV-083 unit`
- IRON opens the connections its tags read. `iron validate` MUST reject a
  command on a connection that no tag reads (`IRON-E135`), because the edge
  could not send it. `REQ-DRV-084 unit`
- `iron validate` MUST reject a `source` whose scheme has no driver yet
  (`IRON-E136`), because the site would not start. `REQ-DRV-085 unit`
- An alias MUST be one path segment — a lowercase ASCII letter followed by
  lowercase letters, digits, or `_` (`plc_01`) — because it names the
  connection in system tag paths, which expressions reference by name;
  `iron validate` rejects any other alias. `REQ-DRV-028 unit`
- `unit` is the MBAP unit identifier. The Implementation Guide (V1.0b,
  §4.4.1.2) recommends `0xFF` for a server directly on TCP/IP and accepts
  `0`; IRON keeps `1` as the default because many devices and gateways
  answer only their configured address. For a direct server the unit id of
  a response is not significant (§4.4.1.3), so it never decides whether a
  response is accepted.
- A connection without an alias is named in system tag paths by its
  literal host made into one path segment: ASCII letters lowercased, every
  character outside `a`–`z`, `0`–`9`, and `_` replaced by `_`, and the
  result prefixed with `ip_` when the host is an IPv4 or IPv6 address, or
  with `h_` when it would otherwise start with a digit or `_`
  (`192.168.10.20` → `ip_192_168_10_20`, `PLC.local` → `plc_local`).
  `iron validate` MUST reject a literal host whose segment equals a defined
  alias or the segment of another literal host. The segments are pinned in
  [`conformance/polling.yaml`](../../conformance/polling.yaml). `REQ-DRV-019 unit`

## OPC UA

```
opcua://<host>/[ns=<index>;]<s=name | i=number | g=guid>
```

Everything after the first `/` is the node id in the notation servers and
their browsers show, taken verbatim: `opcua://plc_02/ns=3;s=Reactor.Temp`.

- `iron validate` MUST reject an address that is not in this form.
  `REQ-DRV-043 unit`

```yaml
# config/connections.yaml
plc_02:
  host: 10.0.0.8
  port: 4840                 # default 4840
  path: UA/Server            # the path of the endpoint URL, when the server has one
  security: Basic256Sha256   # or Aes128_Sha256_RsaOaep, Aes256_Sha256_RsaPss; default none
  server_certificate: "9F:86:…"   # SHA-256 of the one certificate to trust
  user: iron                 # the password is in IRON_OPCUA_PASSWORD_PLC_02
  timeout: 5s                # per request, default 5s
```

- With `security` set, messages are always signed and encrypted, and the
  driver MUST connect only to a server that proves it holds the certificate
  whose SHA-256 is `server_certificate`. Any other certificate, or none
  configured, is refused and logged as `server certificate not trusted`
  with the fingerprint seen; IRON never trusts one by itself. The
  fingerprint is the whole decision: expiry and host name are not checked.
  A connection without one is a warning (`IRON-W121`).
  `REQ-DRV-044 integration`
- The client's own certificate is made on first use and kept in
  `<data dir>/opcua/`, the key readable by its owner only. The server must
  be told to trust `client.der`.
- An unencrypted connection, or an encrypted one that logs in anonymously,
  MUST be a warning (`IRON-W120`), also for a literal host. A `user` or
  `server_certificate` without `security` MUST be an error (`IRON-E122`):
  a password never travels unencrypted. `REQ-DRV-045 unit`
- The password MUST come only from the environment variable
  `IRON_OPCUA_PASSWORD_<ALIAS>`. A `password` field is rejected
  (`IRON-E124`), and `iron server` refuses to start while the variable of a
  connection with a `user` is not set (`IRON-E123`), unless its sources are
  simulated. `REQ-DRV-046 integration`
- A status code MUST decide a point's outcome before its value does: bad is
  a refusal, uncertain is a value of `UNCERTAIN` quality, good is a value.
  A number is accepted when the tag `type` can hold it exactly as a whole
  number or as the nearest float; anything else, an array or text included,
  is undecodable. A status other than good is logged with its name. A node
  the server does not know, from the start or while it is monitored, is
  asked for again every 60 s. A node the server lets the driver read but not
  monitor, as when its limit of monitored items is reached, is read every
  `scan_rate`, and the log says so. `REQ-DRV-047 integration`
- A command MUST be sent once, in its declared `type`, and then read back.
  A status that proves the server refused it is a failure naming that
  status; any other bad status, or no answer, is an unknown outcome.
  `REQ-DRV-048 integration`
- After a lost connection the driver MUST open a new session and subscribe
  every point again. `REQ-DRV-049 integration`
- A gap in the sequence of notifications is a change that never came: it is
  logged and every point is read again.

Not supported: arrays and structures, namespace URIs in addresses, events,
history, discovery, certificates as a user's login, and browsing through
`iron probe`.

## MQTT

IRON is a client (MQTT 3.1.1) of the site's own broker, for sensors and
gateways that publish: Tasmota, Shelly, ESPHome, Zigbee2MQTT, LoRaWAN
gateways. **Tested against Mosquitto and a broker in the tests, not yet with
a real device.** The choices are in
[ADR 0057](../decisions/0057-mqtt-client.md).

```
mqtt://<host>/<topic>[?<parameter>=<value>[&…]]
```

The topic is taken verbatim up to the first `?`, a parameter's value up to
the next `&`; nothing is percent-decoded.

| Parameter | Meaning |
|---|---|
| `field=ENERGY.Power` | The value inside a JSON payload: keys separated by `.`, a number for an element of an array |
| `true=ON&false=OFF` | The payloads that mean true and false, for a `bool`, exactly as sent; without them only `true` and `false` |
| `availability=<topic>` | Where the device, or its last will, says whether it is online |
| `max_age=15m` | How long a value counts without a new message; default the connection's. `none` only together with `availability` |

| Device | Example |
|---|---|
| Tasmota | `mqtt://broker/tele/node/SENSOR?field=DS18B20.Temperature&availability=tele/node/LWT` |
| Zigbee2MQTT | `mqtt://broker/zigbee2mqtt/tank?field=temperature&max_age=2h` |
| ESPHome | `mqtt://broker/node/sensor/temperature/state?availability=node/status` |
| Shelly (Gen2) | `mqtt://broker/shelly-1/status/switch:0?field=output&availability=shelly-1/online` |
| ChirpStack | `mqtt://broker/application/1/device/0102030405060708/event/up?field=object.level&max_age=3h` |

```yaml
# config/connections.yaml
broker:
  host: 10.0.0.5
  security: tls              # default none
  port: 8883                 # default 8883 with tls, 1883 without
  server_certificate: "9F:86:…"   # SHA-256 of the one certificate to trust; without it, a public authority's
  user: iron                 # the password is in IRON_MQTT_PASSWORD_BROKER
  client_id: iron-farm       # default a unique one; set it only when the broker's rules need it
  max_age: 10m               # default 10m
  timeout: 5s                # default 5s
```

- `iron validate` MUST reject an address outside this grammar
  (`IRON-E012`), a wildcard and a shared subscription included: one tag
  reads one topic. It MUST reject
  `true` and `false` on a number, `availability` or `max_age` on a command's
  target, and an array element as a target (`IRON-E127`). The texts are
  pinned in [`conformance/mqtt.yaml`](../../conformance/mqtt.yaml).
  `REQ-DRV-067 unit`
- A payload MUST be read by one rule: its text — the whole payload, or the
  `field`'s — is a decimal number for a numeric tag, and one of the two words
  for a `bool`; a number the `type` cannot hold is refused as for OPC UA.
  Anything else, a missing field and `null` included, is undecodable and
  logged with the topic, the cause, and the payload's beginning. Tags on one topic MUST share one subscription.
  The cases are pinned in the same file. `REQ-DRV-068 integration`
- **A connected broker proves nothing about a device.** A tag MUST be `BAD`
  at once when no message came for `max_age`, whatever its `scan_rate`; while
  its availability topic last said offline or something unknown; and until its topic has said
  something. The device is then silent; the connection is not down. While
  the availability topic has said nothing, a value is `UNCERTAIN`; a value
  from before the device was offline is too. The words are `online`, `Online`, `true` and
  `offline`, `Offline`, `false`, plain or as `{"state": …}`. `max_age=none`
  without `availability` MUST be rejected (`IRON-E128`): nothing would show
  that the device died. `REQ-DRV-069 integration`
- A retained message MUST give a value of `UNCERTAIN` quality until a live
  one comes: the broker does not say how old it is. It shows the last known
  state after a start, and confirms no command and moves no rule. A retained
  availability message counts in full, because the broker replaces it with
  the last will. `REQ-DRV-070 unit`
- A command MUST be published once, with QoS 0 and never retained, so no
  broker keeps it for a device that is away or sends it again. A ping sent
  behind it proves that the broker took it, and nothing more: the outcome is
  then `readback_failed`, which the feedback tag decides. Without an answer
  to that ping within `timeout`, or before the command's deadline, it is `outcome_unknown`, and the connection
  is closed so that nothing unsent leaves later. `field` on a target
  publishes an object with that one field. `REQ-DRV-071 integration`
- A command with an `mqtt://` target MUST have a `feedback_tag`, and one
  that does not read, directly or through a derived tag, the topic the
  command is published on, where IRON would hear itself. A command of any
  protocol MUST NOT be confirmed by a tag that reads an `mqtt://` source,
  directly or through a derived tag, on another connection than the
  command's own: a value said before the command would confirm it. Both are
  `IRON-E129`. The feedback's earlier value MUST
  be `UNCERTAIN` before the command is published, and stay so until the
  broker has taken it, so only what the device says afterwards confirms. `REQ-DRV-072 integration`
- With `security: tls` the driver MUST connect only to a broker whose
  certificate is `server_certificate`, or, without one, is valid for `host`
  under a public authority; any other is logged with its fingerprint before a
  password is sent. The password is handled as for OPC UA (`REQ-DRV-046`),
  in `IRON_MQTT_PASSWORD_<ALIAS>`. A connection without TLS or without a
  `user` MUST be a warning (`IRON-W120`), and `server_certificate` without
  TLS an error (`IRON-E130`). `REQ-DRV-073 integration`
- The driver MUST start a new clean session each time, subscribe again, and
  close a connection on which the broker answered nothing for 10 s plus
  `timeout`. When the broker ends a session within 30 s of its start, as it
  does when another client uses the same `client_id`, each next attempt MUST
  wait longer, up to a minute; two connections to one `host` and `port` with the
  same `client_id` are an error (`IRON-E060`), and to one `host` on two ports a
  warning (`IRON-W122`), because one broker often listens on both. A topic the broker refuses is `BAD` and
  logged. A flood MUST take bounded memory: of messages that arrive
  together, a tag gets the newest, and trouble with one topic is logged once
  a minute, whatever the payloads. A packet over 1 MiB ends the connection.
  `REQ-DRV-074 integration`

A device that publishes only on change needs `availability` with
`max_age=none`, or a periodic report switched on in the device. Repeat the
parameters of one kind of device once, in a [device type](device-types.md).

Not supported: MQTT 5, wildcards, JSON keys that contain a dot, client
certificates, a private certificate authority, WebSocket, Sparkplug B
([deferred](../business/deferred.md)), and listing a broker's topics through
`iron probe`.

## Modbus addressing

```
modbus://<host>/<table>/<address>[?bit=<n>][&order=<order>]
```

| Part | Values |
|---|---|
| `table` | `coil` (read FC01, write FC05) · `discrete` (FC02) · `holding` (read FC03, write FC06/FC16) · `input` (FC04) |
| `address` | **Zero-based protocol address**, decimal or `0x` hex |
| `?bit=` | Bit 0–15 of a holding or input register, for `bool` tags packed into a status word |
| `?order=` | Per-tag override of the connection's byte order |

Normative rules:

- Addresses are zero-based protocol addresses — what goes on the wire.
  Datasheet notations such as `40001` or `4x0001` are **not** accepted in a
  source URI; `iron validate` MUST reject them with a hint giving the converted
  address. The check applies to decimal addresses that look like the
  notation (`4xxxx` on holding registers, `3xxxx` on input registers); an
  address written in hexadecimal is always taken literally, which is how a
  genuine protocol address in that range is expressed.
  `iron generate from-io-list` performs the conversion on import
  ([device-types.md](device-types.md)). `REQ-DRV-009 integration`
- The tag `type` decides how many registers are read: `int16`/`uint16` one,
  `int32`/`uint32`/`float32` two, `float64` four. A `bool` reads one coil or
  discrete input, or one bit of a register when `bit` is given.
- Decoding MUST follow `order`, which names the position of the value's bytes on the wire: `ABCD`
  (big-endian, the Modbus convention), `CDAB` (word-swapped), `BADC`
  (byte-swapped), `DCBA` (little-endian). For a 64-bit value
  the same four orders apply to its four words: `CDAB` reverses the word
  order, `BADC` swaps the bytes inside each word, `DCBA` does both. A wrong `order` is the most common cause of a
  plausible-looking wrong number; [field verification](field-verification.md)
  is what catches it. `REQ-DRV-010 integration`
- `iron validate` MUST reject what no Modbus request can carry: a type other
  than `bool` on `coil` or `discrete`, and a value that runs past address
  65535 (`IRON-E012`). `REQ-DRV-086 unit`
- A multi-register value MUST be read in a single request. It is never
  assembled from two requests. `REQ-DRV-002 integration`
- `iron validate` MUST reject a tag whose value is wider than its
  connection's `max_block`, since it cannot be read in one request; the
  driver MUST refuse to start such a connection and name the points rather
  than split them. `REQ-DRV-020 integration`
- The Modbus driver MUST match each response to its request by transaction
  identifier and discard a response to no pending request (Implementation
  Guide V1.0b §4.4.1.3), and MUST treat a matched response that carries
  another function code, or a number of values other than the number
  requested, as a failed read — never as data. A response whose unit id
  differs from the request's is accepted and reported once per connection
  as a diagnostic. `REQ-DRV-018 integration`

## Modbus RTU

The same tables, types, byte orders, grouping, and commands as above, in RTU
frames: on a serial port (RS-485 or RS-232), or over TCP through a gateway
that passes RTU frames on. The addresses stay `modbus://`; the connection says
how the device is wired. **Not yet tried on a real RS-485 bus**: verified on
pseudo-terminals and against diagslave, on Linux
([ADR 0058](../decisions/0058-modbus-rtu-on-a-shared-line.md)).

```yaml
# config/connections.yaml — two devices on one RS-485 line, one behind a gateway
soil_1:
  serial: /dev/serial/by-id/usb-FTDI_FT232R_A50285BI-if00-port0   # or /dev/ttyUSB0
  baud: 9600           # default 9600
  parity: none         # none (default), even, or odd
  stop_bits: 1         # 1 (default) or 2
  unit: 1              # 1–255, default 1
  timeout: 300ms       # a dead device costs the line this long per attempt
soil_2:
  serial: /dev/serial/by-id/usb-FTDI_FT232R_A50285BI-if00-port0
  unit: 2
  timeout: 300ms
pump_meter:
  host: 192.168.10.40
  port: 4001
  framing: rtu         # RTU frames over TCP; tcp, the default, is Modbus TCP
  unit: 5
```

One connection is one device. Connections with the same `serial`, or the
same `host` and `port` with `framing: rtu`, share one line. Characters have
8 data bits. The adapter must switch the direction of RS-485 itself. A
gateway that speaks Modbus TCP needs no `framing`.

- `iron validate` MUST reject devices of one line whose `baud`, `parity`,
  `stop_bits`, or `framing` differ (`IRON-E131`), two connections with the
  same unit on one line (`IRON-E132`), a field that does not fit how the
  device is wired, and `framing: rtu` without `port` (`IRON-E133`), and
  `unit: 0`, the broadcast address (`IRON-E060`). `REQ-DRV-075 unit`
- A request MUST be the unit, the PDU, and the CRC, and only a frame with
  the unit, function code, length, and CRC the request calls for MUST be
  taken as its answer, however it is split and whatever noise precedes it.
  An adapter that echoes what is sent is recognised by itself, and the echo is never
  taken as an answer; a command is not sent until an answer on the open port
  has shown whether it echoes. On a line with noise before every answer none
  can show it: commands are refused as `line_noisy` and `noise before every
  answer` is logged; polling goes on, except coil reads that look like their
  own answer.
  Bytes that form no valid frame are a timeout and are reported with what
  to check. Frames are pinned in
  [`conformance/modbus-rtu.yaml`](../../conformance/modbus-rtu.yaml). `REQ-DRV-076 integration`
- The connections of one line MUST share one open port and have one request
  on it at a time, sent after at least 3.5 characters of silence (1.75 ms
  above 19200 baud and behind a gateway). They take turns attempt by attempt,
  so a device that does not answer delays the others by at most one attempt
  per turn. The time the characters need at `baud` is added to `timeout`. On
  a line that never falls silent nothing is sent. A
  port on which nothing has answered for 10 s is closed and opened again.
  `REQ-DRV-077 integration`
- An answer MUST be used only when no earlier unanswered request to that
  unit could have the same answer, for polls, commands, and read-backs
  alike. RTU answers name no request, so after a missed answer, and when the
  port opens, the driver first asks the unit a question whose answer cannot
  be mistaken: normally the same registers, one fewer. A unit answers in
  order, so that answer proves the earlier ones are past. Until then its
  tags get no value. A unit that missed its `timeout` is not asked again for
  one more `timeout`. However many answers were lost, a unit that answers
  again is asked such questions until one settles it, never left to wait: the
  time to its next value is the reconnect delay and a few exchanges. A unit
  that answers after its `timeout` never gives a value and is reported as
  `answer after the timeout` with a `timeout` that would be enough.
  `REQ-DRV-078 integration`
- A serial port that does not open MUST be reported with its path, the
  system's error, and the usual cure: the `dialout` group for a refused
  permission, a missing adapter, or another program that holds the port. IRON
  locks the port it uses, so `iron probe` needs the server stopped. The Debian
  package puts its `iron` user into `dialout`. `REQ-DRV-079 integration`
- A command MUST go ahead of the waiting polls of every device on the line,
  waiting for at most two of their exchanges, and MUST NOT be sent once its
  `ttl` has passed while it waited for the line: it then ends as `EXPIRED`.
  One that could not be sent, because the port is gone or the unit does not
  answer the question above, was not written: `connection_down`.
  `REQ-DRV-080 integration`

## Siemens S7

S7 communication over ISO-on-TCP (RFC 1006), the protocol behind PUT/GET: an
S7-300 or S7-400, or an S7-1200 or S7-1500 whose CPU permits PUT/GET. **Not
yet run against a real PLC**: what the CPU must be set to, and what each
refusal usually means, comes from documentation and public reports, not from
IRON's own measurements ([ADR 0056](../decisions/0056-own-s7-client.md)).
The protocol has no encryption, so keep it inside the control network.

```
s7://<host>/<address>
```

| Address | Holds | Tag `type`, the first being what `iron generate` assumes |
|---|---|---|
| `DB10.DBX0.1` | one bit | `bool` |
| `DB10.DBB4` | BYTE, USINT, or SINT | `uint16`, or `int16` for a signed byte |
| `DB10.DBW4` | INT, WORD, or UINT | `int16`, `uint16` |
| `DB10.DBD4` | REAL, DINT, DWORD, or UDINT | `float32`, `int32`, `uint32` |

Markers, inputs, and outputs are written the same way without a block:
`M0.1`, `MB1`, `MW2`, `MD4`, and with `I` or `Q` in place of `M`. Values are
big-endian by protocol, so there is no `order`. 64-bit values, strings,
timers, and counters are not read.

```yaml
# config/connections.yaml
plc_03:
  host: 192.168.10.30
  cpu: s7-300          # s7-300, s7-400, s7-1200, or s7-1500 (default); gives the default slot
  rack: 0              # default 0
  slot: 2              # default 2 for s7-300, 1 for s7-1200 and s7-1500
  port: 102            # default 102; timeout, retries, and evidence as above
```

An S7-1200 or S7-1500 answers only when PUT/GET is permitted in the CPU's
protection settings and the data block has `Optimized block access` cleared,
since an optimized block has no byte offsets.

- `iron validate` MUST reject an address outside this grammar
  (`IRON-E012`) with a hint that gives the corrected address when the text
  is a known other notation: lower case, a leading `%`, `E` and `A` for `I`
  and `Q`, a bit without its number. The accepted and refused texts are pinned
  in [`conformance/s7.yaml`](../../conformance/s7.yaml). `REQ-DRV-060 unit`
- `iron validate` MUST reject a tag or command whose `type` is not one its
  address can hold, naming the address of the same byte that holds it, and
  a command whose target is an input. A byte MUST be read signed or unsigned
  by its tag `type`, and never written truncated. `REQ-DRV-061 unit`
- `rack` and `slot` MUST default as shown above; `iron validate` MUST
  reject `cpu: s7-400` without `slot`, because that slot depends on the
  width of the power supply. `REQ-DRV-062 unit`
- The driver MUST group a scan's reads within the PDU length negotiated with
  the CPU: neighbouring addresses of one area share a block, a hole of up to
  16 bytes is read across, up to 20 blocks share a request, and neither a
  request nor its answer exceeds the PDU. A value is never split between
  blocks. `REQ-DRV-063 integration`
- When the CPU refuses one block of a request, the driver MUST read that
  block's points one by one within the same scan, so only the tags the CPU
  refuses are `BAD` and no other tag loses its quality. An isolated point
  rejoins as in `REQ-DRV-023`. `REQ-DRV-064 integration`
- The driver MUST report a refused connection with the rack and slot it
  used, and a refused address with the address, the code, and the number of
  points, each with a hint that names the usual cause: a wrong rack or slot,
  PUT/GET not permitted, a block that is missing, too short, or optimized.
  `REQ-DRV-065 integration`
- A write MUST be one request with one element of the target's own width; a
  bit is written as a bit, so the CPU changes no neighbouring bit. After an
  acknowledged write the driver reads the target back as Modbus does
  (`REQ-DRV-032`). An answer that says access, address, type, or object was
  refused is `FAILED` with reason `refused_<status>`; any other error code
  does not say the write did not happen and is `outcome_unknown`.
  `REQ-DRV-066 integration`
- The driver MUST match each answer to its request by the PDU reference and
  discard any other, and MUST put an answer split over several ISO telegrams
  together even when a timeout falls between them, so a late answer is
  never taken for the answer to another read. `REQ-DRV-082 integration`

`iron probe` does not read S7 devices yet.

## Simulator addressing

The simulator is a polled driver whose points are signal generators instead
of device addresses. It is the only source in `iron dev`
([cli.md](cli.md#iron-dev)) and never opens a connection, so a `sim://`
source names no host and needs no entry in `connections.yaml`.

```
sim://<generator>
```

The same `<generator>` text, without `sim://`, is what
`iron dev --set <tag>=<generator>` accepts. This section is the one place
the generator grammar is defined.

| Generator | Value | Meaning, with `t` the time since the simulator started |
|---|---|---|
| `sine:<min>:<max>:<period>` | number | `(min + max)/2 + (max − min)/2 · sin(2π · t / period)`: starts at the midpoint, rising |
| `walk:<start>:<step>[:<min>:<max>]` | number | A random walk: `start` at the first sample, then each sample adds `step · (2u − 1)` with `u` uniform in `[0, 1)`, clamped to `[min, max]` when given |
| `step:<before>:<after>:<at>` | number or bool | `before` while `t < at`, `after` from `at` on |
| `cycle:<dwell>:<v1>:<v2>[:<v>…]` | number or bool | `v1`, `v2`, … in turn, each held for `dwell`, repeating |
| `follow:<expr>:<tau>` | number | A process generator: the first sample is `<expr>`'s value, then each sample moves a first-order lag toward it, `target + (previous − target) · e^(−Δt/tau)` with `Δt` the time since the previous sample |
| `integrate:<expr>:<start>:<min>:<max>` | number | A process generator: `start` at the first sample, then each sample adds `<expr>` (a rate per second) times `Δt`, clamped to `[min, max]` |
| `calc:<expr>` | number or bool | A process generator: `<expr>`'s value at the sample |

- A number is written `[-]digits[.digits]` (`20`, `-4.5`) and lies within
  ±10¹⁵ — checked on the value after it is parsed to a 64-bit float, so no
  generator arithmetic overflows; a bool is `true` or `false`.
  A duration (`period`, `at`, `dwell`) follows
  [tag-model.md](tag-model.md#durations).
- `iron validate` MUST reject a `sim://` source that does not match the
  grammar above or breaks one of its constraints: `min < max` for `sine` and
  for a bounded `walk`, `step > 0`, a bounded walk's `start` within
  `[min, max]`, `period` and `dwell` of at least `1ms`, at least two values
  in a `cycle`, and the values of one `step` or `cycle` all numbers or all
  bools. The diagnostic names the generator's grammar. `REQ-DRV-013 unit`
- `iron validate` MUST reject a generator whose value kind does not match
  the tag `type`: `sine` and `walk` on a `bool` tag, a bool `step` or `cycle`
  on a numeric tag, a numeric one on a `bool` tag. `REQ-DRV-014 unit`
- A generator's value MUST be a pure function of the generator text, `t`,
  the tag's `scan_rate`, and the tag path, so the same project produces the
  same values on every run and in every implementation. Time advances in
  samples: the value at `t` is the value of sample `k = floor(t / scan_rate)`,
  taken at `k · scan_rate`. A `walk` draws its `u` values from SplitMix64
  seeded with the 64-bit FNV-1a hash of the tag path's UTF-8 bytes; `u` is
  the generator's output shifted right by 11 bits, divided by 2⁵³. Sample
  values are pinned in [`conformance/sim.yaml`](../../conformance/sim.yaml). `REQ-DRV-015 unit`
- Before the hand-off, a generator's value MUST be held as the tag `type`
  holds it: for an integer `type` rounded to the nearest integer, halves
  away from zero, and saturated to the type's range; for `float32` rounded
  to the nearest `float32`; otherwise unchanged — what a register of that
  type would hold. `REQ-DRV-017 unit`
- The simulator MUST hand the agent each held value as a driver hands a raw
  value, with quality `GOOD` (without `--sim`, see `REQ-DRV-087`). Scaling, range quality, deadband, and alarms
  then apply unchanged ([tag-model.md](tag-model.md#scaling),
  [edge-agent.md](edge-agent.md)); with no `scaling` the generator's value
  is the engineering value. The hand-off is part of the `iron-edge`
  acquisition loop ([edge-agent.md](edge-agent.md#acquisition-pipeline)). `REQ-DRV-016 integration`
- `iron server` without `--sim` MUST publish a tag whose `source` is
  `sim://` with quality `UNCERTAIN`, or `BAD` where the pipeline makes it
  so, never `GOOD`: the number is invented, and on a real site nobody may
  take it for a measurement. A tag derived from it is no better
  (`REQ-EXP-007`), and no rule acts on it. The start names such tags in
  its output and in the log
  ([ADR 0069](../decisions/0069-an-invented-value-is-never-good.md)). `REQ-DRV-087 integration`

### Process generators

`follow`, `integrate`, and `calc` make a simulated plant behave as a
coupled one: a pump that runs draws a tank down. `<expr>` is the one
expression language ([expressions.md](expressions.md)); it reads other
tags by path and may not contain `:`. Why an expression and not a second
mini-language: [ADR 0042](../decisions/0042-process-simulation.md).

- A process generator MUST read the value the simulator holds for each tag
  it references, as held by the tag `type` and before `scaling`, and MUST
  be a pure function of its text, the sample index, and those values.
  Within a wake-up the simulator evaluates points so that a tag is
  evaluated after every tag it reads; the same wake-up's value of a read tag
  is the one used. A read tag on a slower scan rate supplies its latest
  value. When the expression cannot be evaluated the generator keeps its
  previous value, and has none — a `BAD` reading — until it can.
  Process samples are pinned in `conformance/sim.yaml`. `REQ-DRV-035 unit`
- `iron validate` MUST reject a process generator that reads a tag that does
  not exist, has no simulation (a `sim://` source or `simulate`), or has
  `scaling`, and one on a tag that has `scaling` (`IRON-E027`). `REQ-DRV-036 unit`
- `iron validate` MUST reject a process generator whose expression is not
  well typed, whose type is not a number for `follow` and `integrate`, or
  whose type does not match a `calc` tag's `type` (`IRON-E028`);
  `REQ-DRV-014` applies to `follow` and `integrate` on a `bool` tag. `REQ-DRV-037 unit`
- `iron validate` MUST reject process generators that read each other,
  directly or through others, naming each tag on or behind the cycle
  (`IRON-E029`); the edge MUST refuse a plan that contains one. `REQ-DRV-038 unit`
- A process generator MUST only feed acquisition under `--sim` and
  `iron dev`: it writes to no device and acts on nothing. `--set` MUST
  refuse a process generator, because it names tags in the project's files. `REQ-DRV-039 unit`

### Simulating a device tag

A tag that reads a device keeps its real `source` and says, beside it, what
it reads in development:

```yaml
zone_1:
  air_temperature:
    source: modbus://gh_node_1/holding/0x0000
    simulate: "walk:24:0.5:18:32"
    type: float32
```

`simulate` holds a generator in the grammar above, without `sim://` — the
same text `--set` takes. It is optional: no project needs it to run, and
the one fact "what this signal does in the simulator" lives with the tag it
describes ([ADR 0025](../decisions/0025-simulation-beside-the-source.md)).
Under `iron server --sim` and `iron dev` the tag reads the generator; a
`--set` for the tag overrides it; without `--sim` it is never read.

- `iron validate` MUST check `simulate` as it checks a `sim://` source
  (`REQ-DRV-013`, `REQ-DRV-014`, the same diagnostics), and MUST reject it
  with `IRON-E026` on a derived tag, whose simulation follows from its
  inputs, and on a tag whose `source` is already `sim://`. `REQ-DRV-030 unit`
- With `--sim`, a tag whose `source` is not `sim://` MUST read its
  `simulate` generator when it has one; `--set` for the tag takes
  precedence. A tag with neither is not acquired (`REQ-CLI-005`). `REQ-DRV-031 integration`

## Polling

For polled drivers.

- Points on the same connection, table, and scan rate form a **scan group**.
- A driver MUST refuse to start a point whose `scan_rate` is zero, naming
  the point, rather than poll it in a loop. `REQ-DRV-029 integration`
- `iron validate` MUST reject a `scan_rate` of zero on a tag with a
  `source` (`IRON-E065`), so the refusal above is found before the edge
  starts. `REQ-DRV-034 unit`
- Within a scan group the driver MUST coalesce adjacent addresses into
  blocks of at most `max_block` registers, reading across at most `max_gap`
  unrequested registers. The default `max_gap` is 0 because some devices
  answer an exception for undefined registers. `REQ-DRV-003 integration`
- For `coil` and `discrete` a block MUST hold at most 2000 bits, the
  protocol's limit, whatever `max_block` says; `max_block` counts registers
  and lies in 1–125. `max_gap` counts unrequested addresses in every table.
  Points that share registers (bits of one status word, a value and its low
  word) share a block. Block plans for given points and limits are pinned
  in [`conformance/polling.yaml`](../../conformance/polling.yaml). `REQ-DRV-021 integration`
- Every value decoded from one response MUST carry the same acquisition
  timestamp. `REQ-DRV-011 integration`
- A protocol exception for a block marks every point in that block `BAD`;
  the agent MUST then retry the affected points individually on the next
  scan so one bad address does not hide its neighbours, and report the
  offending address as a diagnostic. `REQ-DRV-004 integration`
- What an exception means decides what happens next, per the Modbus
  Application Protocol V1.1b3 §7. The driver MUST isolate a block's points
  only on `0x02` (illegal data address) and `0x03` (illegal data value: a
  read IRON sends always has a valid quantity, so the device rejects the
  block's shape); the points then have the exception as their outcome.
  `0x05` (acknowledge), `0x06` (server busy), and `0x0B` (gateway target
  failed to respond) are a timeout for the block's points, `0x0A` (gateway
  path unavailable) is unreachable, and any other code is an exception
  outcome; for all of these the block is read whole again on the next scan.
  The mapping is pinned in
  [`conformance/polling.yaml`](../../conformance/polling.yaml). `REQ-DRV-022 integration`
- An isolated point MUST rejoin block reads after 10 consecutive clean
  individual reads; each later isolation of the same point doubles the
  count, up to 1000, so an address that keeps failing inside a block is
  retried as part of it ever more rarely. A rejoin attempt MUST NOT cost a
  healthy point its quality: when a block containing a point that was
  isolated before is answered with an isolating exception, the exception is
  not the outcome of its points — they are isolated again with the doubled
  count and read individually within the same scan, and those reads are
  their outcomes. The extra requests lengthen that scan; if it then
  overruns, the overrun is counted like any other. A diagnostic names the
  table, first address, and count of every request answered with an
  exception, so once a point is alone it names the offending address. `REQ-DRV-023 integration`
- **Scan overrun.** If a scan group cannot complete within its scan rate,
  the agent MUST NOT queue scans. It skips to the next due time and counts
  the overrun. Overruns are visible, never silent. `REQ-DRV-005 integration`
- Due times MUST be fixed multiples of the scan rate from the group's
  first scan of a connection. A scan that finishes after the next due time
  skips every due time before it finished and counts one overrun per
  skipped due time; a scan that finishes exactly on the next due time is on
  time. `REQ-DRV-024 integration`

## Supervision

Each connection runs as an independent supervised task.

- A slow, hung, or unreachable device MUST NOT delay polling of any other
  connection. `REQ-DRV-006 integration`
- Every request has a timeout, and `timeout` MUST be greater than zero. A
  connection that fails MUST be closed and reopened with exponential
  backoff and jitter: the first delay is 500ms, each failed attempt doubles
  it up to 30s, the delay actually waited is drawn uniformly from its upper
  half so connections that failed together do not retry together, and the
  delay returns to 500ms once the connection has answered a request.
  `REQ-DRV-025 integration`
- Every read MUST be sent at most `1 + retries` times,
  each attempt bounded by `timeout`: a read not answered within
  `timeout` is sent again until it has been sent `1 + retries` times. A
  command's write is sent once (`REQ-DRV-033`). A read still unanswered, answered invalidly, or cut off
  by a closed connection fails the connection. The points of that read and
  of the rest of its scan, and every point of the connection not read since
  the connection was opened, then have a timeout as their outcome — so a
  slow scan group is never left without an outcome while a faster one
  keeps failing. A connection attempt that fails gives
  every point of the connection the outcome unreachable, once per outage.
  `REQ-DRV-026 integration`
- A consequence of that rule: when one block of a fast scan group never
  answers, the connection fails on that block every time, and the points of
  slower groups receive timeouts instead of being read at all. Their count
  of consecutive timeouts then advances once per failed connection, not
  once per their own scan period.
- A connection MUST have at most one request in flight; a request waits
  for the one before it to be answered or to time out. A read's retries run
  inside one request slot, so a request that has to wait — a command write
  included — waits at most `(1 + retries) × timeout` for the slot. The
  `concurrency` parameter, which would allow more, is not implemented yet. `REQ-DRV-027 integration`
- While a connection is down its points take their quality from these
  outcomes ([edge-agent.md](edge-agent.md#data-quality)): a failed read is
  a missed scan (`UNCERTAIN`, `BAD` from the third in a row), a failed
  connection attempt is an unreachable device (`BAD` at once).
- A panic inside a driver task MUST be contained to that connection: the
  task is restarted with the same backoff, the agent keeps running, and every
  point of the connection is unreachable until it is read again. `REQ-DRV-007 integration`
- Writes share the connection but not the queue: a command write MUST NOT
  wait behind a full scan cycle. The command executor's request is sent
  ahead of pending reads, but between two reads that are due at most two
  commands MUST go first, so a nonstop stream of commands never stops
  polling. `REQ-DRV-008 integration`
- A TCP connection the driver gives up MUST be reset, not closed gracefully:
  otherwise the operating system goes on resending what the device has not
  received, and a command reported as an unknown outcome could reach the
  device minutes later, when the cable is back. `REQ-DRV-081 integration`
- A write that times out or is cut off by a closed connection may have
  executed, and a write sent again after a timeout may execute twice. A
  command write MUST therefore be sent once and never again, whatever
  `retries` says; a timeout or a closed connection is reported as an
  unknown outcome ([command-path.md](command-path.md#execution)), and the
  connection is closed and reopened as after a failed read. The read-back
  is a read and is retried like one. A write to a connection that is not
  open, a connection attempt included, fails at once and is never held for
  the reconnect; one still waiting behind a read when its TTL ends is not
  sent. A write that finds 16 already waiting on an open connection fails at
  once with reason `write_queue_full`, not `connection_down`. The supervisor owns the queue of writes, so this holds for every
  driver. `REQ-DRV-033 integration`

## Writes

Only the command executor holds a connection's write handle
([read-write-separation.md](read-write-separation.md)); a driver started
without one has no way to write.

- A Modbus write MUST use FC05 for a coil, FC06 for a value of one
  register, and FC16 for a value of two or four registers — always one
  request, never a multi-register value split across requests — with the
  registers in the target's byte order (the connection's `order`, or the
  target's `?order=`). A reply MUST echo the request (FC05, FC06) or its
  address and count (FC16), or be an exception; anything else is an
  invalid reply. After an acknowledged write the driver reads the target
  back, compares the raw registers or bit with what it wrote, and hands the
  executor the observed value and whether they match. A target with `?bit=` is not written: one
  bit of a register would need a read-modify-write that the device can
  race (`IRON-E051`). `REQ-DRV-032 integration`

### System tags

The agent publishes its own health as ordinary tags in the reserved `_iron`
area, so it is visible on dashboards and kept in history like plant data:

| Tag | Type | Meaning |
|---|---|---|
| `_iron.<edge id>.connections.<alias>.online` | bool | The connection is established and answering |
| `_iron.<edge id>.connections.<alias>.overruns` | uint32 | Scan overruns since agent start |

`<alias>` is the connection's alias, or for a literal host its segment as
defined in [Connections](#connections).

In v1 system tags are display and history only: no alarm can be configured
on them. A connection that is lost, and a device behind it that sends
nothing, raise [built-in alarms](alarm-engine.md#a-lost-connection).

## Testing a driver

Drivers run against a protocol simulator in `cargo test`. The conformance set includes: all four byte orders for every
multi-register type, block coalescing at the `max_block` boundary, an
exception inside a block, a timeout, a disconnect during a request, and a
scan overrun.
