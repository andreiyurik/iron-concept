---
status: draft
type: vision
---

# Why IRON

A pump station runs on files that nobody else can read. The screens are in one
vendor's project file, the PLC logic in another, the tag list in a spreadsheet,
and the reason for last month's change in somebody's head. When that person is
away, the plant can be neither explained, nor tested, nor handed over.

IRON puts all of it into one folder of plain text with a history. One program
checks it, simulates it, and runs the screens, alarms, and history. Your PLC
still runs its own logic, loaded with the tool you use today.

## What changes for you

| Today | With IRON |
|---|---|
| "Who changed this limit?" is a phone call | `git log` names the person, the day, and the reason they wrote |
| A change is tried on the running plant | `iron test --sim` tries it on your laptop first, with the PLC logic |
| The tenth pump is the first one copied by hand | One line; a fix in the pump's description reaches all ten |
| A proven solution stays with whoever built it | A [package](../guides/packages.md): screen, alarms, PLC block, and tests from a Git repository |
| Every tag costs money | No fee per tag, screen, or user. Apache 2.0, and the files are yours |
| An AI agent is either forbidden or trusted | It writes the project; a change that can move equipment [waits for a person](../guides/working-with-an-agent.md#3-what-it-cannot-do-and-why) |

## Whom it helps first

- **You look after equipment** and want to see it, keep its history, and be
  told when something is wrong. [Run a station](../guides/first-project.md) on
  your own computer, before you buy anything.
- **You program PLCs** and want to review and test before you travel to site.
  [Write the logic with its test](../guides/plc-logic.md).
- **You learn or teach** and have no controller.
  [Five lessons](../guides/learn/README.md) from a blinking lamp to two pumps.
- **You build with an AI agent.** [Give it the project](../guides/working-with-an-agent.md)
  and keep the start button.

## When not to use it

- **You need a proven system today.** IRON is a prototype. It has never run on
  a real PLC or a real site, and nobody has opened its export in CODESYS yet.
  [What works today](../status.md) is the full list.
- **You want to click through an installer on Windows.** IRON runs on Linux, and
  until the first release you [install it](../guides/first-project.md#1-install)
  from a build on GitHub or from source.
- **You need support with a contract, or certified software.** Buy it from
  someone who sells it; the [honest comparison](honest-comparison.md) says who
  is better at what.
- **You need a safety function.** Emergency stops, safety PLCs, and interlocks
  stay in hardware made for them. IRON [never replaces them](../specs/security.md).

## Why it can be simpler

Much of the weight of industrial software is earned: plants can kill people,
and slow, careful change saves lives. That holds for the controller and for
the safety system. The layer above them, which shows, records, and warns,
carries little of that weight. In many products it still inherited the closed
files, the fee per tag, and the single Windows machine. That layer IRON rebuilds, and it keeps
the care where it counts: [reading and commanding are separate
paths](../specs/read-write-separation.md), and every command is checked and
written down.

## Where this is going

**We want a pump station to be as easy to start, share, and improve as a web
app.** None of the following is reached yet:

1. **A first real site**, small and watched closely. Everything else depends on
   what it teaches.
2. **Proven equipment from other people.** A pump, a boiler, or a greenhouse
   zone, installed like a library and improved by everyone who runs one.
3. **One open ecosystem**, from the PLC logic to the operator's screen, owned by
   the people who run the plant.

The steps and their order: [roadmap](../business/roadmap.md). What we believe
and why: [beliefs](beliefs.md).
