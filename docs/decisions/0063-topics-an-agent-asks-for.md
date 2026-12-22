---
status: proposed
type: decision
---

# ADR 0063 — AGENTS.md holds what every task needs, and the rest is a topic an agent asks for

## Context

An agent's client puts `AGENTS.md` into every conversation. The file had
grown to 22 KB, because each new part of IRON added its section: an agent
that changes one alarm limit read how mimics choose a colour. A small local
model has no room for it, and a large one follows a long list of rules less
well. Every package and driver that follows would add more.

## Decision

- **`AGENTS.md` holds what is needed before the agent knows its task**: the
  loop, what only a person decides, the safety rules, where files live, the
  commands that add and change an entry, and one example of a tag.
- **The rest is topics** — one text per kind of file — printed by
  `iron explain --topic NAME`, and by the same `topic` argument of the MCP
  `explain` tool. `AGENTS.md` lists them, each with when to read it.
- **What protects people and equipment is never only in a topic.** The person
  gate, that an agent sends no command, and that no secret goes into a file
  are in `AGENTS.md` in full; a topic may repeat how they apply to its file.
- **A topic needs no valid project.** It is answered when the project does
  not load, because that is when it is needed.
- **The topics are in the binary**, not in the project, so they match the
  version that checks the files.

## Alternatives

- **Topic files in the project.** Each would be a file `iron new` writes and
  nobody updates when the binary changes; `blank` would hold more
  documentation than configuration.
- **A new command.** `explain` is already where an agent asks what something
  is; another tool costs every MCP session its description.
- **MCP resources.** Many clients do not show them to the model.
- **Only the validator's hints.** They correct a mistake, but a hint cannot
  say that two pumps should have been one type.

## Trade-offs

- An agent that does not ask writes from the general rules alone. The
  validator then catches what is wrong, but not what is merely clumsy.
- One more call before the first change of each kind.

## Revisit when

- Agents given the project are seen skipping the topic they need.
- `AGENTS.md` passes 8 KB, which a test refuses.
