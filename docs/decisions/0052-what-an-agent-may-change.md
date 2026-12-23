---
status: proposed
type: decision
---

# ADR 0052 — What an agent may change, and what is left to a person

## Context

[ADR 0011](0011-ai-native-surface.md) gave agents the validator and the
generator; an agent could still not change a limit, run a scenario, or see a
mimic without reading raw files. Giving it `edit` raises the question the
WRITE path answers at run time: which changes may a program make alone? The
behaviour is in
[agent-interface.md](../specs/agent-interface.md#what-only-a-person-decides).

## Decision

- **The gate looks at effect, not at paths.** Two validated projects are
  compared and a change is judged by whether a command can feel it. Guarding
  `config/commands/` alone would miss the tag a rule reads, where a changed
  scaling opens a vent.
- **A mimic with a button is guarded whole.** What an operator sees decides
  what they press, and swapped captions or an invisible STOP need no change
  to a binding. Judging which drawing change misleads is a person's work.
- **One gate for every operation of the CLI and MCP.** `edit`, `generate`,
  the IO list import, `package`, `plc import`, and `probe --write` share it,
  so a new operation inherits it. The mimic editor of `iron dev` does not
  pass it: there a person draws in a browser, and a question at a terminal
  they may not see would stop them. An agent that calls the editor's endpoint
  therefore gets around the gate, for mimics only.
- **MCP refuses by default; the CLI asks at the terminal.** The refusal
  carries the exact command to run, so accepting costs one paste and a
  four-digit number. The number is new each time, because a fixed `yes` was
  accepted when it was pasted before the question. The CLI only warned at first, and agents that had been asked for the
  change ran the command themselves. It now asks on the controlling
  terminal, as `sudo` does. Neither the CLI nor the MCP server has an option
  to skip that: an agent would use it. The server had one,
  `--allow-equipment-changes`, and it was removed.
- **It is a guard rail, and the docs say so.** An agent with a shell can go
  around it. The boundary for that agent is review of the branch and a
  deployment a person starts; `iron review --check` makes the review hard to
  get wrong.
- **An invalid result is refused, not written with diagnostics.** `iron dev`
  reloads what is on disk and the rest of the tools refuse an invalid
  project; a batch covers changes that are only valid together.
- **Live reads use a credential that cannot write.** The server refuses a
  read token on anything but a `GET`, in the one guard every route passes,
  so a route added later is covered. A viewer's login would have worked but
  is a password, and one role change away from acting.
- **A person places the token; the agent only benefits from it.** Address and
  token are the process's environment, not tool arguments, or a page the
  agent reads could tell it to send the token elsewhere.
- **No remote MCP transport.** A cloud agent has a checkout and a shell in
  its sandbox: it runs the same `iron` binary there, over stdio or as a CLI,
  and hands over a branch.

## Alternatives

- *A confirmation parameter on the tool* — the agent fills it in itself.
- *MCP elicitation, the client asking the person* — not every client has it,
  and the server cannot tell who answered.
- *An approvals file or signed change* — a second review system beside Git.
- *Streamable HTTP transport* — a network listener that writes
  configuration needs authentication and an origin policy, and serves nobody
  the sandbox does not.
- *An `outputSchema` per tool* — optional in the protocol, and it costs
  every client context for documents that vary by question.
- *Paging `explain`* — area, reference, and mimic already narrow it; an
  oversized answer is cut and says how to ask for less.

- *Expiring or per-area tokens* — deferred with a trigger
  ([deferred.md](../business/deferred.md)).

## Trade-offs

- A harmless change to a commanded entry, such as its description, or to
  the colour of a mimic with a button, also needs a person. Over-reporting is the safe side.
- When a side does not validate, the comparison sees only what resolved, so
  `--check` fails on it instead of guessing.
- A script cannot apply such a change with the CLI, and whoever types the
  number at a terminal is trusted as a person, which an agent with a shell can
  imitate.

## Revisit when

- an agent platform without a sandbox needs the tools over a network;
- people type the number without reading the change: the gate is then too
  wide.
