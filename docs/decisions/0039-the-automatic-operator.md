---
status: proposed
type: decision
---

# ADR 0039 — The automatic operator: rules that send declared commands through the Command Service

## Context

Supervisory automation was deferred until "a real Level 1 site with no
controller" asked for it ([deferred.md](../business/deferred.md)). IRON's
target user is exactly that site: a small farm or greenhouse whose
nodes read sensors and drive relays but run no logic of their own. For
it, "open the vent above 28 °C" is the first thing it wants, and today
the honest answer is Home Assistant or Node-RED
([guides/hardware.md](../guides/hardware.md)). We treat the trigger as
fired by that definition, not by a single site.

The danger the deferral named is real: a wrong rule moves a machine. So
a rule must be no more powerful than a careful operator at a screen.

## Decision

- **A rule is an operator, not a controller.** It watches tags, and when
  its condition starts or stops holding it sends one declared command
  with one literal value — the request a person would make — through the
  Command Service, with every check a person's request gets. It never
  retries; a refusal is journaled and the rule waits for its next change.
  The rules are in [command-path.md](../specs/command-path.md#rules-the-automatic-operator).
- **Declared on the command it drives**, as `rules:` under a command in
  `config/commands/`: the file stays optional and nothing new is
  required. The command's author decides it may be automated: a rule on
  a command that requires confirmation or a role above `operator` is
  refused by `iron validate`.
- **Conditions are the one expression language**, read on the READ side.
  Hysteresis is two conditions (`when`, `until`), delays are the alarm
  detector's. No new language, and no expression on the WRITE path: the
  automatic operator runs in the runtime's wiring beside HTTP, reads the
  tag engine's current values, and submits through the `Commander` like
  the HTTP endpoint does. It runs inside the Command Service's
  subsystem ([ADR 0034](0034-one-subsystem-contract.md)), so a failure
  stops the site whole.
- **Manual mode is operating state, not configuration.** An operator
  puts an area, a command, or one rule in manual; the rule then sends
  nothing, and the Command Service refuses a rule's request as well.
  It is journaled in the command journal and survives a restart, like
  shelving is alarm state. It does not change the config hash and does
  not widen the adjustment set ([ADR 0013](0013-bounded-runtime-adjustments.md)).
- **A rule acts as `rule:<path>` with role `operator`**: a service
  identity no login can take, since user names cannot hold a colon.

## Alternatives

- **Rules in a new `config/rules/` directory** — a sixth file kind and a
  second place to look for what writes a command.
- **One threshold with a deadband** — needs a comparison parsed out of
  the expression; two conditions say the same and allow any bool.
- **Evaluation inside the Command Service** — would put an expression
  context on the WRITE path.
- **Disable as a config adjustment** — would change the config hash and
  stop the edge accepting commands until it caught up.
- **Re-send the wanted value on every evaluation** — a refusal would loop
  and a manual write would be overwritten within seconds.

## Consequences

- A rule starts released at every start; a condition that already holds
  sends its value once, the cooldown and `max_step` still apply.
- Leaving manual does not replay a missed change.
- `iron validate` warns when a command with rules declares no
  `protection`: the hardware that stops the equipment if a rule is wrong.
- Schedules ("close the valve at 2 am") are not in this slice and stay
  in [deferred.md](../business/deferred.md).

## Revisit when

- A site needs a rule to write a value computed from tags rather than a
  literal — that is closed-loop control and belongs in a controller.
- A site asks for a schedule a condition on a tag cannot express.
