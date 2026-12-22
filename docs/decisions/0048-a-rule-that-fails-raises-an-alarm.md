---
status: proposed
type: decision
---

# ADR 0048 — A rule that fails raises an alarm; it still does not retry

## Context

A rule sends once per change and never retries
([ADR 0039](0039-the-automatic-operator.md)). A rule "too hot, open the vent
to 50 %" on a command with `max_step: 30` and the vent at 0 was refused at
runtime, and only the command journal and the process log said so. On an
unattended greenhouse that loses the crop.

## Decision

- **One system alarm per rule**, `failed`, raised by the runtime's automatic
  operator from the command journal's record. The journal is the one source
  of the outcome: a refusal and a late result are read from it the same way,
  and reading the last record at start covers a crash between the two. The
  rules are in
  [command-path.md](../specs/command-path.md#when-a-rules-command-does-not-take-effect).
- **The alarm's time is the outcome's time**, so the alarm journal's own
  identity (`REQ-ALM-010`) makes a repeated reading announce nothing. After
  the clock steps back an outcome is dated just past the last one instead,
  so that it is not lost; a restart may then announce it once more.
- **Only the rule's newest command is judged.** A failing one that a newer
  one replaced says nothing about where the equipment should be now.
- **One list of the server's system alarms**, derived from the project and
  read by the alarm journal and the notifier. Before it the `correction`
  alarm was in the journal only and reached nobody's phone.
- **Priority 1, not configurable.** IRON cannot know what an idle rule costs,
  a site with one notification policy has the `critical` one, and other
  system alarms use it.
- **Manual clears it.** The rule is no longer expected to act.
- **`iron validate` separates certain from possible.** A person can move the
  equipment, so no single refusal is certain. That the rules alone cannot get
  from one of their values to another is certain, and it is an error: they
  would work only with a person in between. Anything that depends on where
  the equipment stands is a warning.

- **A rule that cannot see is a second alarm, `blind`, one for the site.**
  It has no command to judge. One dead connection blinds many rules, so
  per-rule alarms would bury the cause; the log names the rules. Five
  minutes outlast a device's reboot.
- **The first send waits for its feedback** instead of being refused. Nothing
  is retried: the rule has not acted yet, and it looks at its condition only
  once it can.

## Alternatives

- **One alarm per command** — two rules on a command would clear each other.
- **A lower priority, or a field for it** — a site without that policy hears
  nothing; no site has asked.
- **Clear when the condition passes** — the rule failed; it stays until it
  works again or a person takes over.
- **An error for every value `max_step` could refuse** — forbids `max_step`
  on almost every command with a rule.

## Consequences

- Acknowledging silences the alarm; it stays active until the rule succeeds.
- After an upgrade a rule whose last command had failed raises it once.
- `max_step` was written against a person's typing error; on a command with
  a rule it costs a warning. The greenhouse example drops it from the vent.

## Revisit when

- **A stepping ramp or a bounded retry is wanted.** The alarm wakes a person;
  it does not open the vent. Two failures could be handled by machine: a
  value beyond `max_step`, reached by several confirmed steps, and a refusal
  for a passing reason (`feedback_unknown` just after a start, `cooldown`,
  `EXPIRED` on a link drop), sent again a bounded number of times while the
  rule still wants it and nobody else wrote. Both make a rule issue more
  than one command per change, against `REQ-CMD-020`, and need an answer to
  a person writing in the middle. The case is strong for unattended sites.
- A site needs a rule's failure below priority 1.
