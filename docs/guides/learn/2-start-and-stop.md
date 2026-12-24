---
status: draft
type: guide
---

# Lesson 2. Start and Stop

At the end a button switches a light on, another switches it off, and a test finds
the mistake when you confuse the two. You need the project of
[lesson 1](1-a-blinking-lamp.md).

## 1. Name the buttons and the light

```bash
cd ~/iron-projects/lamp
iron generate tag room.start --source modbus://plc/discrete/1 --type bool
iron generate tag room.stop --source modbus://plc/discrete/2 --type bool
iron generate tag room.light --source modbus://plc/discrete/3 --type bool
```

The answers say *`iron validate` fails until this is done*. You did nothing wrong: the
program does not know the new names yet. A button is true only while a finger is on it.
Give the program the names, in `plc/plc/room.st`. Above `VAR_OUTPUT` add what it reads:

```iecst
VAR_INPUT
  room_start : BOOL;
  room_stop : BOOL;
END_VAR
```

Under `room_signal : BOOL;` add `room_light : BOOL;`, and above `END_PROGRAM` a light that
is always off:

```iecst
  room_light := FALSE;
```

## 2. Say what must happen

Write the test before the logic. Create `test/sim/scenarios/light.yaml`:

```yaml
name: light
timeline:
  - { t: 0s, set: { room.start: false, room.stop: false } }
  - { t: 1s, set: { room.start: true } }
  - { t: 2s, set: { room.start: false } }
  - { t: 4s, set: { room.stop: true } }
  - { t: 5s, set: { room.stop: false } }
  - { t: 7s, set: { room.start: true, room.stop: true } }
assertions:
  - { at: 3s, expect: { room.light: true } }
  - { at: 6s, expect: { room.light: false } }
  - { at: 8s, expect: { room.light: false } }
```

`timeline` is what the finger does. At 3 s nobody presses anything and the light must
still be on. At 8 s both buttons are pressed: **stop wins**, because off is the safe side.
`iron test --sim` fails, as it must:

```text
✅ blink
❌ light
   at 3s: expected room.light true, got false
1 passed, 1 failed
```

## 3. Make it pass

Replace `room_light := FALSE;` with the one line that does the work:

```iecst
  room_light := (room_start OR room_light) AND NOT room_stop;
```

The light is on if start is pressed **or it was already on**, and stop is not pressed. The
old value of `room_light` is the memory. Electricians call this a *seal-in* circuit.
`iron test --sim` now answers:

```text
✅ blink
✅ light
2 passed
```

## 4. Break it

Confuse the buttons, as it happens at the end of a long day:

```iecst
  room_light := (room_stop OR room_light) AND NOT room_start;
```

`iron validate` finds nothing wrong: this is correct Structured Text. The test does:

```text
✅ blink
❌ light
   at 3s: expected room.light true, got false
   at 6s: expected room.light false, got true
1 passed, 1 failed
```

At 3 s, after start, the light is off. At 6 s, after stop, it is on. Now put the
right line back.

On a real machine a stop button is wired the other way round: its signal is true until
somebody presses it. Then a broken wire looks like a pressed button, and the machine
stops. The line then ends with `AND room_stop`, without the `NOT`. An emergency stop is
not a line of this program at all; it cuts the power in hardware.

## Exercise

The room gets a second stop button at the door, `room.door_stop`, address
`modbus://plc/discrete/4`. Add the tag, and its variable under `room_stop : BOOL;`. Then
create `test/sim/scenarios/door.yaml`:

```yaml
name: door
timeline:
  - { t: 1s, set: { room.start: true } }
  - { t: 2s, set: { room.start: false } }
  - { t: 4s, set: { room.door_stop: true } }
  - { t: 5s, set: { room.door_stop: false } }
assertions:
  - { at: 3s, expect: { room.light: true } }
  - { at: 6s, expect: { room.light: false } }
```

The test fails at 6 s: the light is still on. Change the last line of the program until
the answer is `3 passed`.

Next: [A pit and a pump](3-a-pit-and-a-pump.md).
