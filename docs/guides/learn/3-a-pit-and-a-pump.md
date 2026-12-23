---
status: draft
type: guide
---

# Lesson 3. A Pit and a Pump

Until now the test moved every value by hand. At the end of this lesson the pit fills
and empties by itself, and the program and the pit answer each other.

## 1. Make the pump work

Do steps 1 to 4 of [PLC logic](../plc-logic.md#1-describe-the-signals); if you have the
project `sump_site`, you did them already. The pump starts above 80 % and stops below
30 %. The gap between the two numbers is called *hysteresis*. Step 4 there shows what
happens without it.

`iron test --sim` must answer `✅ pump_cycle`, and `30.0` must be back in the program.

## 2. Give the pit some water

```bash
cd ~/iron-projects/sump_site
iron generate tag sump.rain --source "sim://step:2:2:0s" --type float32 --unit "%/s" --range "[0, 10]"
iron edit add sump.pump.simulate "step:false:false:0s"
iron edit add sump.level.simulate "integrate:sump.rain - if(sump.pump, 5, 0):50:0:100"
```

`iron edit` shows each line it adds, marked with `+`.

- `simulate` says how a value moves when there is no real plant. A real site ignores it.
- `sump.rain` is the water that flows in, 2 % of the pit each second. It is not in the
  PLC: only the simulation has it.
- The level starts at 50 and stays between 0 and 100. Each second it gains the rain and
  loses 5 if the pump runs. `integrate` means "add it up over time".
- The pump gets a start value only, off. In a test the program computes it.

Now the level depends on the pump, and the pump on the level. This circle is called a
*closed loop*.

## 3. Let it run

Work it out on paper first. From 50 to 80 at 2 per second takes 15 seconds; then the
pump wins by 3 per second. Create `test/sim/scenarios/pit_by_itself.yaml`:

```yaml
name: pit_by_itself
assertions:
  - { at: 10s, expect: { sump.pump: false } }
  - { at: 20s, expect: { sump.pump: true } }
  - { at: 40s, expect: { sump.pump: false } }
  - { at: 60s, expect: { sump.pump: true } }
```

There is no `timeline`: nobody touches anything.

```bash
iron test --sim
```

```text
✅ pit_by_itself
✅ pump_cycle
2 passed
```

To see a number, expect a wrong one. Add this line at the end, and test again:

```yaml
  - { at: 25s, expect: { sump.level: 0 } }
```

```text
❌ pit_by_itself
   at 25s: expected sump.level 0, got 50.5
✅ pump_cycle
1 passed, 1 failed
```

The level was 50.5 % on its way down. Remove the line.

This pit is a drawing, not a measurement: a real one has waves, a slow sensor, and a
pump that gets weaker. A real sensor also breaks, which is the next lesson.

## Exercise

Heavy rain brings 6 % each second, more than the pump can take. The program cannot
help, so a person must know. This is what an *alarm* is for: it tells, and never acts.
Create `test/sim/scenarios/heavy_rain.yaml`:

```yaml
name: heavy_rain
timeline:
  - { t: 0s, set: { sump.rain: 6 } }
assertions:
  - { at: 4s, expect: { sump.level.high: normal } }
  - { at: 30s, expect: { sump.pump: true, sump.level.high: active } }
```

Add the alarm `sump.level.high` with a limit of 95.
[Alarms and commands](../alarms-and-commands.md#1-add-an-alarm) shows the command for
another tag. You are done when the answer is `3 passed`.

Next: [Protection](4-protection.md).
