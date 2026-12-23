---
status: proposed
type: decision
---

# ADR 0064 — The PLC compiler runs inside limits, in IRON's own process

## Context

`iron validate` runs IronPLC on every save, and on packages from strangers.
IronPLC trusts its input. Its parser goes back and reads again, so one
parenthesis left open inside a hundred others never ends. It copies nested
types: a chain of 1000 structures took 660 MB (release build, x86_64), and the
memory grows with the square of the chain. A panic can be caught in Rust; a
stack overflow, a failed allocation, or an endless loop cannot.

## Decision

- What would exhaust the stack, the memory, or grow exponentially is counted
  from the text and refused before IronPLC sees it, at its line and with what to
  change. The numbers are in [plc-logic.md](../specs/plc-logic.md)
  (REQ-PLC-016, 023, and 027).
- What only takes long is covered by one time limit of 60 s. The compiler runs
  on a thread of its own; when the time is over, IRON answers and leaves it.
- Before it starts, IRON asks for the memory the source needs and gives it
  back, so a process with a memory limit gets an error instead of an abort.

## Alternatives

- **A child process with limits of the operating system.** It holds against any
  input. It also needs a second way into the binary, a format for the compiled
  program, and a different mechanism on each system, and it says only that
  something was too much, not where. A verdict would depend on the computer for
  every large program, not only for the slowest.
- **Only the time limit.** The abandoned thread of an exponential input never
  ends: `iron dev` would lose a processor core at each such save.
- **Fixing the parser upstream.** Right, and worth proposing; IRON would still
  need limits for the next case.

## Trade-offs

- The limits are a model of a third-party compiler. A new version of it needs
  the fuzz target `structured_text` run again, and a new kind of input that
  exhausts memory is a crash until a limit is added.
- Correct code with more than about 11 nested parentheses is refused.
- In a long-running process a thread left behind uses a core until it finishes,
  and no program can be checked meanwhile. Otherwise each save would add one.
- The memory check sees the limit of the process, not a container's or the
  system's: there the kernel still ends the process.

## Revisit when

Fuzzing or a user finds a second input that ends the process, or IronPLC gets
limits of its own.
