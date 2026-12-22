---
status: proposed
type: decision
---

# ADR 0057 — MQTT: an adopted codec, our own session, and what a broker does not prove

## Context

[ADR 0050](0050-industrial-protocols-and-the-driver-seam.md) adopts
`rumqttc`. Read closely, its event loop keeps unacknowledged publishes and
sends them again after a reconnect, which is what a command must never do,
and its TLS feature brings a second `rustls-webpki` and the unmaintained
`rustls-pemfile`. MQTT itself has no read-back, says nothing of a message's
age, and reports the broker's health, not the device's.

## Decision

1. **`rumqttc`'s 3.1.1 packet codec, without its client.** The session is
   ours on tokio: connect, subscribe, ping, publish. TLS is the `rustls`
   already in the binary. Every broker at small sites speaks 3.1.1.
2. **One address holds everything about reading a value**, like Modbus's
   `?order=`: field, words, availability, age. No mapping file, no
   expression.
3. **Words are named, never guessed.** `ON` is true only where the address
   says so. Availability alone has a closed list, because five product
   families share it and any other word makes the tag `BAD`.
4. **Age is limited by default, to 10 minutes.** Too short shows at once as
   a `BAD` tag and a log line that names the field; too long hides a dead
   sensor. Switching it off needs an availability topic.
5. **Retained is `UNCERTAIN`**, a quality that already confirms no command
   and moves no rule.
6. **Commands go out with QoS 0.** QoS 1 may deliver twice, and lets a
   broker hold a command for a device whose persistent session is away. The
   ping behind the publish gives the proof QoS 1 would have given: the
   broker has read it. The socket discards unsent bytes when it is closed.
7. **What confirms a command must be said after it.** An MQTT value may be
   minutes old and still `GOOD`; a command for the state the device last
   reported would be confirmed by the past. So the feedback becomes
   `UNCERTAIN` first, and the driver waits (`Event::Checkpoint`) until the
   edge has taken that in before it publishes. Only on the command's own
   connection is the order of messages known, so the validator refuses MQTT
   feedback from any other, for a command of any protocol. If the command
   never goes out, the doubt is lifted.
8. **A password without TLS is a warning, not the error it is for OPC UA**:
   most sensors at these sites cannot do TLS, and a password on the farm's
   network is better than none.

## Alternatives

- *`rumqttc`'s client with its queue emptied by hand.* Safety would rest on
  the internals of a crate.
- *`rumqttc-next`.* Active, but the same resend and one maintainer.
- *One connection per device, with its availability in `connections.yaml`.*
  Repeats the broker and the password for every sensor.
- *Retained values as `GOOD` while the device is online.* A device that
  restarted while the broker was down is online with an old retained value.
- *Confirming a command by PUBACK.* It is the broker's word, not the
  device's.

## Trade-offs

- A device that reports only changes is `UNCERTAIN` after IRON restarts,
  until its next message.
- A command that repeats the state a device already has stays unknown when
  the device does not report it again.
- A Modbus, S7, or OPC UA command cannot be confirmed by an MQTT sensor.
- After a command, a device that reports only changes and changes nothing
  leaves its feedback `UNCERTAIN` until its next message.
- Messages that arrive in one read collapse to the newest, so a pulse of
  milliseconds can be missed, as with any polled device.
- A private certificate authority is not supported: pin the broker's
  certificate, and change the pin when it is renewed.

## Revisit when

- A site needs Sparkplug B, or MQTT 5's message expiry for commands.
- A site has so many devices that one missing wildcard costs a day of typing.
- `rumqttc` gets an advisory: the codec is small enough to own.
