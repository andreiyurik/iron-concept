---
status: draft
type: guide
---

# Connect a Device

At the end of this page IRON reads two values from one real Modbus device, and
you know that the numbers are right.

*Modbus* is a simple protocol that many sensors, meters, drives, and PLCs speak.
A device keeps its values in numbered boxes called *registers*.

> **Tried on a simulator only.** The answers below came from a program on the
> same computer that behaves like a Modbus sensor, at `127.0.0.1`, port `1502`.
> IRON has never been connected to a real PLC. Use your device's address, and
> compare each number with the device's own display.

You need the `iron` program ([install](first-project.md#1-install)), the
device's register list from its manual, and permission to read the device: this
is traffic on a plant network.

## 1. Name the device

```bash
iron new farm
cd farm
iron generate connection sensor_1 --host 127.0.0.1 --port 1502 --unit 1
```

`sensor_1` is now the device's name in this project. `--port` can be left out
when it is 502, the usual one. `--unit` is the device's Modbus number, often 1.

## 2. Look at the registers

`iron probe` only reads, slowly, and never writes:

```bash
iron probe sensor_1 --holding 0-5
```

```text
...
holding 0–5
  0      215    0x00D7
  1      0      0x0000
  2      60293  0xEB85
  3      16417  0x4021
  4      exception 2: illegal data address: nothing at this address
...
```

The device answered, and it has values at 0 to 3. If you see `stopped` instead,
the hint below it says what to check: address, port, or unit number.

## 3. Add a tag

A *tag* is one named value: `tank.temperature` is the tag `temperature` in the
area `tank`. The manual of this sensor says: register 40001 holds the
temperature, as a whole number, in tenths of a degree.

```bash
iron generate tag tank.temperature --source 40001 --connection sensor_1 --type int16 --unit "°C" --range "[0, 100]"
```

```text
✅ tag tank.temperature added to config/tags/tank.yaml
⚠️  converted datasheet address 40001 to modbus://sensor_1/holding/0 (zero-based)
✅ 2 tags, 0 commands — valid
```

Manuals count registers from 40001, and the protocol counts from 0. IRON
converted the number and tells you so: compare it with the manual.

## 4. Scale it

The register holds 215 and the display shows 21.5 °C. IRON never converts a
value unless the file says how:

```bash
iron edit add tank.temperature.scaling "{ raw: [0, 1000], engineering: [0, 100] }"
```

Raw 0 to 1000 now means 0 to 100 °C, so 215 is 21.5 °C.

## 5. Find the byte order

The pressure is a number with a decimal point (`float32`). It fills two
registers, and makers do not agree on the order of its four bytes. A wrong order
gives a wrong number, not an error. The display shows 2.53 bar:

```bash
iron generate tag tank.pressure --source 40003 --connection sensor_1 --type float32 --unit bar --range "[0, 10]"
iron probe sensor_1 --expect tank.pressure=2.53 --write
```

```text
...
holding/2: 0xEB85 0x4021
  float32  CDAB  2.53  ✅ match
  float32  BADC  -2.2111508e-35
  float32  DCBA  6.522937e-19
  float32  ABCD  -3.2217995e26
...
✅ tank.pressure: source is now modbus://sensor_1/holding/2?order=CDAB (config/tags/tank.yaml)
```

You gave the number on the display with `--expect`, and only one order matches it.
`--write` put that order into your file, never into the device.

## 6. Watch it live

`iron dev` never talks to devices, so live values need `iron server`, and that
needs a user. Keep its data outside the project folder:

```bash
rm config/tags/site.yaml
iron user add admin --role admin --data-dir ~/farm-data
iron server --data-dir ~/farm-data
```

The first line removes `site.temperature`, an invented value that came with the new
project: on a real site it would look like a measured one. Type a new password
twice, at least 8 characters, then open <http://127.0.0.1:4000>, log in as `admin`,
and choose **Tank**: 21.5 °C and 2.53 bar.

Now unplug the device. Within seconds both values are gone and the screen says
**BAD**. Every value in IRON has a *quality*:

| Quality | Meaning | What to do |
|---|---|---|
| `GOOD` | The device answered, and the value is possible | Use it |
| `UNCERTAIN` | One answer was missed, or the value is outside its scaling or range, as with a broken wire | Check the sensor |
| `BAD` | The device does not answer or refuses. There is no value | Check the device and the cable; the server's terminal names the connection |

An old number is never shown as if it were new.

## The same device over RS-485

*Modbus RTU* is the same protocol over a two-wire cable (RS-485), through a USB
adapter. Only the connection changes; tags and steps stay the same. Find the
adapter's name with `ls /dev/serial/by-id/`, take the speed and parity from the
manual, and write one entry per device on the cable:

```yaml
soil_1:
  serial: /dev/ttyUSB0
  baud: 9600
  parity: none
  unit: 2
```

Then run `iron probe soil_1 --holding 0-3`. Stop `iron server` first, because one
program at a time can use the port. This too was tried on a simulated cable
only, not on a real RS-485 bus. All the settings:
[Modbus RTU](../specs/protocol-drivers.md#modbus-rtu).

## Other protocols

The steps are the same, but `iron probe` reads Modbus only.

| Protocol | Example `source` | Details |
|---|---|---|
| Siemens S7 | `s7://plc_s7/DB10.DBD4` | [S7](../specs/protocol-drivers.md#siemens-s7): the PLC must permit PUT/GET |
| OPC UA | `opcua://plc_opc/ns=3;s=Reactor.Temp` | [OPC UA](../specs/protocol-drivers.md#opc-ua): encryption and login |
| MQTT | `mqtt://broker/tele/barn/SENSOR?field=DS18B20.Temperature` | [MQTT](../specs/protocol-drivers.md#mqtt): sensors behind a broker |

Next: [Alarms and commands](alarms-and-commands.md).
