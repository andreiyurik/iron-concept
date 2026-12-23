---
status: draft
type: guide
---

# Connect a Device

At the end of this page IRON reads two values from one real Modbus device, and
you know that the numbers are right.

*Modbus* is a simple protocol that many sensors, meters, drives, and PLCs speak.
A device keeps its values in numbered boxes called *registers*; this page reads its
*holding* registers, the usual kind.

> **Tried on a simulator only.** The answers below came from a program on the
> same computer that behaves like a Modbus sensor, at `127.0.0.1`, port `1502`.
> IRON has never been connected to a real PLC. Use your device's address, and
> compare each number with the device's own display.

**No device yet?** Give a tag invented values instead: [the last section](#no-device-yet).

You need the `iron` program ([install](first-project.md#1-install)), the
device's register list from its manual, and permission to read the device: this
is traffic on a plant network.

## 1. Name the device

```bash
cd ~/iron-projects
iron new farm
cd farm
rm config/tags/site.yaml
iron generate connection sensor_1 --host 127.0.0.1 --port 1502 --unit 1
```

The `rm` line removes an invented temperature that comes with a new project: this
one shows a real device only. `sensor_1` is now the device's name in this project.
`--port` can be left out when it is 502, the usual one. `--unit` is the device's
Modbus number, often 1.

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

The device answered, and it has values at 0 to 3. An *exception* is the device saying
no: here, that it has no register 4. If you see `stopped` instead, as in
`stopped: no answer within the timeout`, the hint below it says what to check:
address, port, or unit number.

## 3. Add a tag

A *tag* is one named value: `tank.temperature` is the tag `temperature` in the
area `tank`. The manual of this sensor says: register 40001 holds the
temperature, as a whole number, in tenths of a degree. Such a number is an `int16`:

```bash
iron generate tag tank.temperature --source 40001 --connection sensor_1 --type int16 --unit "°C" --range "[0, 100]"
```

```text
✅ tag tank.temperature added to config/tags/tank.yaml
⚠️  converted datasheet address 40001 to modbus://sensor_1/holding/0 (zero-based)
✅ 1 tag, 0 commands — valid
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
iron user add admin --role admin --data-dir ~/farm-data
iron server --data-dir ~/farm-data
```

Type a new password twice, at least 8 characters, then open
<http://127.0.0.1:4000>, log in as `admin`, and choose **Tank**: 21.5 °C and 2.53
bar.

Now unplug the device. Within seconds both values are gone and the screen says
**BAD**. Every value in IRON has a *quality*:

| Quality | Meaning | What to do |
|---|---|---|
| `GOOD` | The device answered, and the value is possible | Use it |
| `UNCERTAIN` | One answer was missed, or the value is outside its scaling or range, as with a broken wire | Check the sensor |
| `BAD` | The device does not answer or refuses. There is no value | Check the device and the cable; the server's terminal names the connection |

An old number is never shown as if it were new. Ctrl-C in the terminal stops the
server. [Save your work](first-project.md#6-test-it-and-save-the-change) with Git.

## The same device over RS-485

*Modbus RTU* is the same protocol over a two-wire cable (RS-485), through a USB
adapter. Only the connection changes; tags and steps stay the same. Plug the adapter
in and run `ls /dev/serial/by-id/`: that name stays the same after a restart, which
`/dev/ttyUSB0` does not. Take the speed and parity from the manual, and add one entry
per device on the cable to `config/connections.yaml`:

```yaml
soil_1:
  serial: /dev/serial/by-id/NAME-FROM-THE-LIST
  baud: 9600
  parity: none
  unit: 2
```

Then stop `iron server`, because one program at a time can use the port, and run
`iron probe soil_1 --holding 0-3`. If the answer is "Permission denied", on Debian
and Ubuntu run `sudo usermod -aG dialout $USER`, log out, and log in again. This
too was tried on a simulated cable only, not on a real RS-485 bus. All the
settings: [Modbus RTU](../specs/protocol-drivers.md#modbus-rtu).

## Other protocols

The steps are the same, but `iron probe` reads Modbus only.

| Protocol | Example `source` | Details |
|---|---|---|
| Siemens S7 | `s7://plc_s7/DB10.DBD4` | [S7](../specs/protocol-drivers.md#siemens-s7): the PLC must permit PUT/GET, which has no login: keep it inside the control network |
| OPC UA | `opcua://plc_opc/ns=3;s=Reactor.Temp` | [OPC UA](../specs/protocol-drivers.md#opc-ua): encryption and login |
| MQTT | `mqtt://broker/tele/barn/SENSOR?field=DS18B20.Temperature` | [MQTT](../specs/protocol-drivers.md#mqtt): sensors behind a broker |

## No device yet

A *tag* is one named value: `well.level` is the value `level` of the area `well`.
`iron dev` talks to no device, so a tag without `simulate` shows **UNKNOWN** there. Say
how its value moves, and you can build the alarms and the screen before the sensor
arrives. In the `my_station` project from [Your first project](first-project.md):

```bash
cd ~/iron-projects/my_station
iron generate tag well.level --source modbus://ps_plc/holding/0x0100 --type float32 --unit m --range "[0, 10]" --simulate "sine:2:8:60s"
iron dev
```

`sine:2:8:60s` swings between 2 and 8 once a minute. Open
<http://127.0.0.1:4000>. IRON makes a screen for every area by itself: choose **Well** on
the left. Ctrl-C in the terminal stops `iron dev`. `simulate` acts only under `iron dev`;
`iron server` reads the address in `source`. To arrange a screen yourself,
`iron generate dashboard well` writes a screen like it, with a graph below, into
`config/dashboards/well.yaml`, for you to edit.

Next: [A pump and ten more](a-pump-and-ten-more.md).
