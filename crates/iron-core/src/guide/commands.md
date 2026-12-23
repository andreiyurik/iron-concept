# Commands (`config/commands/*.yaml`)

The only path that writes to equipment. A command needs a `target` and a
`type`; it may add `limits`, `max_step`, `requires_role`, `requires_confirm`,
`cooldown`, and a `feedback_tag` that reads back what happened, with
`feedback_timeout` (10s by default) and `feedback_tolerance` (1 % of the
limits by default). A bool command's `cooldown` runs from start to start and
never holds back `false`, so make `true` the value that starts the machine.
`max_step` is measured from the feedback tag, so it needs
one. A tag never has a `target`; a command is never a tag.

```yaml
site:
  vent_setpoint:
    target: modbus://gh_node_1/holding/0x0010   # a coil or whole holding registers; never ?bit=
    type: float32
    unit: "%"                                   # the feedback tag's unit
    limits: [0, 100]
    feedback_tag: site.vent_position
    feedback_timeout: 30s
```

`iron validate` names what a command cannot do (IRON-E051 target,
IRON-E052 feedback, IRON-E053 limits, IRON-E055 `requires_role: viewer`)
with a hint. Under `iron dev` and `iron server --sim` the simulator stands
in for the device and the feedback tag follows the write; under `iron
server` a command goes to the device, sent by a logged-in user whose role
is at least `requires_role`. Every request, its user, and its outcome are in
the command journal (`GET /api/v1/commands`).

### Rules: the automatic operator

For a site whose devices run no logic of their own, a command may carry
`rules:` that send it when a condition on tags starts or stops holding,
through the same checks as a person, acting as `rule:<path>` with role
`operator`:

```yaml
    protection: "Vent motor end-stops and thermal relay"   # what stops the equipment if a write is wrong
    rules:
      zone_1_hot:
        when: "zone_1.air_temperature > 28"    # a bool expression over tags
        until: "zone_1.air_temperature < 26"   # optional: the hysteresis
        on_delay: 30s
        off_delay: 60s
        value: 50                              # sent once when it becomes active
        release: 0                             # optional: sent once when it is released
```

A rule sends once per change and never retries a refusal. When its command
does not take effect, the priority-1 system alarm `failed` on
`_iron.server.rules.<rule path>` is raised; it clears when the rule next
succeeds or is put in manual. Rules whose inputs stay unreadable for 5
minutes raise `blind` on `_iron.server.rules`. `max_step` applies to rules too: values the
rules cannot step between are an error (IRON-E059), and a value refused from
some positions of the equipment is a warning (IRON-W090). A rule cannot drive a
command with `requires_confirm: true` or a role above `operator`
(IRON-E057), and a command with rules and no `protection` is a warning
(IRON-W004). An operator puts a rule, its command, or its area in manual
from the UI (`POST /api/v1/manual`); a rule in manual sends nothing. A rule
is not closed-loop control and not protection: those stay in the device.

A rule can run on the clock instead of a condition — a window or a moment
of the server box's local time (its OS time zone), never both kinds in one
rule (IRON-E058):

```yaml
    rules:
      daylight: { from: "06:00", to: "20:00", days: "mon-fri", value: true, release: false }
      night_close: { at: "02:00", value: false }   # sent once at 02:00; no release
```

A window re-asserts its value once when the server starts inside it; a
missed `at` is never replayed, and nothing fires while the clock is untrusted.

Users are not in the project: they are made on the server's host with
`iron user add NAME --role viewer|operator|engineer|admin` (the first one
`--role admin`), never by an agent and never in Git. An agent never issues
commands — it may only propose command specs for a human to review
(see "What only a person decides").
