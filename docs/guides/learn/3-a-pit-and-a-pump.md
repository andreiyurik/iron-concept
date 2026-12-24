---
status: draft
type: guide
---

# Lesson 3. A Pit and a Pump

Until now the test moved every value by hand. At the end of this lesson the pit fills
and empties by itself, and the program and the pit answer each other.

## 1. Make the pump work

Open [PLC logic](../plc-logic.md#1-describe-the-signals) and do its steps 1 to 4. Come back
here when you reach *5. Take it to CODESYS*. If you have the project `sump_site`, you did
them already. The pump starts
above 80 % and stops below 30 %. The gap between the two numbers is called *hysteresis*. Step 4 there shows what
happens without it.

`iron test --sim` must answer `✅ pump_cycle`, and `30.0` must be back in the program.

## 2. Give the pit some water

```bash
cd ~/iron-projects/sump_site
iron generate tag sump.rain --source "sim://step:2:2:0s" --type float32 --unit "%/s" --range "[0, 10]"
iron edit add sump.pump.simulate "step:false:false:0s"
iron edit add sump.level.simulate "integrate:sump.rain - if(sump.pump, 5, 0):50:0:100"
```

- `simulate` says how a value moves when there is no real plant. A real site ignores it.
- `sump.rain` is the water that flows in; only the simulation has it. `step:2:2:0s` is
  "2 before, 2 after, change at 0 s": always 2 % of the pit each second.
- The level starts at 50 and stays between 0 and 100. Each second it gains the rain and
  loses 5 if the pump runs. `integrate` means "add it up over time".
- The pump gets a start value only, off. In a test the program computes it.

Level and pump now depend on each other. This circle is called a *closed loop*. A value
that a test sets wins over the simulation, so `pump_cycle` still tests what it did.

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

The level was 50.5 % on its way down. Remove the line. A real pit also has waves and a
sensor that breaks, which is the next lesson.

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

The test fails: there is no such alarm. Add it. Priority 1 is the most urgent, 4 the
least; the message is what the person on shift reads.

```bash
iron generate alarm sump.level.high --limit 95 --priority 1 --message "Pit nearly full: call the pump service"
```

The answer is `3 passed`. Now work out on paper in which second the level reaches 95.
Check it with two more lines: `normal` one second before, `active` one second after.

Next: [Protection](4-protection.md).
