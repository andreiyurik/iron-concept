---
status: draft
type: guide
---

# Lesson 1. A Blinking Lamp

At the end you have a program that makes a lamp blink, and a test that proves it.

## 1. Name the lamp

```bash
cd ~/iron-projects
iron new lamp
cd lamp
rm config/tags/site.yaml
iron generate connection plc --host 192.168.60.10
iron generate tag room.signal --source modbus://plc/discrete/0 --type bool
mkdir -p plc/plc test/sim/scenarios
```

The last answer ends with `✅ 1 tag, 0 commands — valid`.

- A *tag* is one named value of the plant. `room.signal` is our lamp: true is on, false
  is off. Such a value is a `bool`.
- `plc` is our name for the controller. Its address is invented, and nothing connects to
  it. Its program lives in `plc/` in a folder with that name, so in `plc/plc`.
- `rm` removes the sample tag of a new project.

## 2. Write the program

Create `plc/plc/room.st`:

```iecst
PROGRAM Room
VAR_OUTPUT
  room_signal : BOOL;
END_VAR
VAR
  timer : TON;
END_VAR
  timer(IN := NOT timer.Q, PT := T#1s);
  IF timer.Q THEN
    room_signal := NOT room_signal;
  END_IF;
END_PROGRAM
```

A PLC runs the whole program from top to bottom, again and again. One such round is a
*cycle*. `VAR_OUTPUT` is what the program computes: `room_signal` is the tag
`room.signal`, with `_` for the dot. `VAR` is what it keeps for itself.

`TON` is a *timer*. While `IN` is true it counts, and after the time `PT` its answer
`Q` becomes true. When `IN` is false it starts again from zero. Here `IN` is "not
finished yet", so the timer starts itself again each time, and each time the
lamp changes.

How often is a cycle? Create `plc/plc/task.st`, which says every 100 ms:

```iecst
CONFIGURATION room_plc
  RESOURCE cpu ON PLC
    TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);
    PROGRAM room WITH main_task : Room;
  END_RESOURCE
END_CONFIGURATION
```

```bash
iron validate
```

```text
✅ 1 tag, 0 commands — valid
```

## 3. See it blink

You see it in a test, not on a screen: `iron dev`, which `iron new` suggested, does not
run PLC programs. A test names a moment and the value the lamp must have then. Create
`test/sim/scenarios/blink.yaml`:

```yaml
name: blink
assertions:
  - { at: 500ms, expect: { room.signal: false } }
  - { at: 1500ms, expect: { room.signal: true } }
  - { at: 2500ms, expect: { room.signal: false } }
  - { at: 4s, expect: { room.signal: true } }
```

```bash
iron test --sim
```

```text
✅ blink
1 passed
```

Off, on, off, on: it blinks. The time is computed, so you do not wait.

## 4. Look closer

Does the lamp change every second? Add two lines at the end of `blink.yaml`:

```yaml
  - { at: 2100ms, expect: { room.signal: false } }
  - { at: 2200ms, expect: { room.signal: false } }
```

```bash
iron test --sim
```

```text
❌ blink
   at 2.1s: expected room.signal false, got true
0 passed, 1 failed
```

The lamp went on at 1.0 s and off at 2.2 s, not at 2.0 s. A PLC looks at the timer only
once in a cycle. One cycle sees that it has finished, the next sets it back to zero, the
one after starts it: two cycles of 0.1 s are lost. Remove the two lines.

## Exercise

Make a slow lamp that changes every 3 seconds. First replace the lines under
`assertions:` with these, and see the test fail:

```yaml
  - { at: 2s, expect: { room.signal: false } }
  - { at: 4s, expect: { room.signal: true } }
  - { at: 7s, expect: { room.signal: false } }
```

Then change one thing in `room.st` until `iron test --sim` answers `1 passed`.

Next: [Start and stop](2-start-and-stop.md).
