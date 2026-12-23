---
status: draft
type: guide
---

# Make Something for IRON

You have a pump, a driver, a calculation, or a report that other sites could
use. You do not need Rust and you do not change IRON.

| You made | It is | Go to |
|---|---|---|
| Equipment: values, alarms, a screen, PLC logic, tests | a **package**, text in a Git repository | [Packages](packages.md) |
| A program that **produces** values | a program on MQTT, OPC UA, or Modbus | [A program that gives values](#a-program-that-gives-values) |
| A program that **uses** values | a program on the HTTP API | [A program that reads the site](#a-program-that-reads-the-site) |

If your value is arithmetic over other values, you need none of these: write a
`derived:` tag ([expressions](../specs/expressions.md)).

Every command and output below is from a real run with Mosquitto on one Linux
computer.

## A program that gives values

IRON connects to your program's broker or server as a client, the same way it
reads a device. The easiest way in is MQTT, and the site needs a *broker*, a
small server such as [Mosquitto](https://mosquitto.org) that passes messages on.
IRON does not include one.

This program calculates a dew point. Install its library with
`pip install paho-mqtt`:

```python
import math
import time

import paho.mqtt.client as mqtt

TOPIC, STATUS = "calc/greenhouse/dew_point", "calc/greenhouse/status"

client = mqtt.Client(mqtt.CallbackAPIVersion.VERSION2, client_id="dew-point")
client.will_set(STATUS, "offline", retain=True)
client.on_connect = lambda c, *_: c.publish(STATUS, "online", retain=True)
client.connect("127.0.0.1", 1883)
client.loop_start()

while True:
    temperature, humidity = 21.5, 60.0
    gamma = math.log(humidity / 100) + 17.62 * temperature / (243.12 + temperature)
    client.publish(TOPIC, round(243.12 * gamma / (17.62 - gamma), 2))
    time.sleep(5)
```

Three things make it honest:

- The message is a plain number. For JSON, name the field with `?field=`.
- `will_set` makes the broker say `offline` when the program dies.
- The value is not *retained* (kept by the broker), so an old number never
  arrives as a new one.

Make a project, and name the broker and the value in it:

```bash
iron new my_site
cd my_site
iron generate connection broker --host 127.0.0.1
iron generate tag greenhouse.dew_point --type float32 --unit "°C" --range "[-40, 60]" \
  --source "mqtt://broker/calc/greenhouse/dew_point?availability=calc/greenhouse/status&max_age=1m"
```

`iron dev` never connects to anything outside, so run the real server. It needs
a folder for its data, outside the project, and a first user:

```bash
iron user add admin --role admin --data-dir ~/site-data
iron server --data-dir ~/site-data
```

Open <http://127.0.0.1:4000> and log in: the page **Greenhouse** shows
13.41 °C, with history like any other tag. Kill the program, and three seconds later the tag is `BAD` with no value. Leave
`availability` out, and a dead program's last number still counts as good until
`max_age` has passed: 10 minutes when you do not set it.

**Before a real site:** give the broker TLS and users, and give your program its
own user that may publish only to its own topics. On an open broker any program
can forge a sensor or switch a relay. `iron validate` warns about this.

An OPC UA or Modbus program works the same way, but it must be the server that
IRON connects to ([protocols](../specs/protocol-drivers.md)). We have run this
only with MQTT.

## A program that reads the site

On the site's computer, make a token with the server's data folder. It can read
and can never send a command:

```bash
iron token add report --data-dir ~/site-data
```

```bash
curl -H "Authorization: Bearer iron_read_…" \
  "http://127.0.0.1:4000/api/v1/current?tag=greenhouse.dew_point"
```

```json
{"now":1797986956735,"tags":{"greenhouse.dew_point":{"clock_suspect":false,"quality":"GOOD","ts":1797986946683,"value":13.40999984741211}}}
```

Always read `quality` with `value`: show nothing as current that is not `GOOD`.
History, alarms, and the rest: [the HTTP API](../specs/api.md#endpoints).

On a site installed as a service, the folder is `/var/lib/iron` and
the command runs as its user: `sudo -u iron iron token add report --data-dir
/var/lib/iron`. The server answers only its own computer until it is started with
`--listen`; from another computer the address is then `https://`.

- **Ask again to follow a value.** The live WebSocket is for logged-in people.
- **A web page of your own needs its own server** that holds the token. A
  browser may not call IRON from another site's page.
- **Never ask a person for their IRON password.** It can send commands; your
  token cannot.

A tool that changes a project's files uses `iron edit`, `iron generate`, or
[MCP](working-with-an-agent.md), so comments stay and the result is checked.
A change that can move equipment is written only when a person accepts it at a
terminal; without one the answer is `needs_person`.

## Let people find it

Put the topic `iron-package` or `iron-program` on your GitHub repository, and say in the
README what it was tested on. There is no registry.
