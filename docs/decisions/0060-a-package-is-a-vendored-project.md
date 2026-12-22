---
status: proposed
type: decision
---

# ADR 0060 — A package is an ordinary project, copied into the site's Git

## Context

A type describes a pump once per project; the next project starts again. A
tested pump should be installed like a Ruby gem, but a plant has no internet,
a change can move equipment, and whoever reviews it must see it. The author
of a package is a stranger, and its reader may be an LLM agent.

## Decision

- **A package is an IRON project with `package.yaml`.** Its types and shared
  PLC blocks are the product; its tags, connections, and scenarios are the
  bench that proves them. An author needs no new tool or format: `iron dev`,
  `iron validate`, and `iron test` work in it as they are.
- **Its files are copied unchanged into `packages/<name>/` and committed.**
  The site builds and runs with no network, and an upgrade is a diff.
  `packages/lock.yaml` records source, commit, and a content hash.
- **Git is the distribution**: an address and a tag. The `git` program
  fetches, with a user's own credentials and none of the hooks.
- **Parameters are the device type's parameters**, overrides are the
  instance's, and a deeper change is a type that `extends`. No template
  language and no edited copies.
- **Type names carry the package's name**, so two packages cannot collide,
  and a name in a diff says where it came from.
- **A list of what is allowed**, not of what is forbidden: files IRON
  understands, by place and extension; the rest is left out and named.
- **A package that has a command or a PLC block goes to a person**, even
  before an instance exists, and that person applies exactly the shown hash.
- **An update is written even when the project must follow it.** Refusing
  would force the engineer to break the instances first.
- **A `.st` file directly in `plc/` is shared by every program**, a package's
  or the project's own. Otherwise a block would be copied per PLC.

The rules are in [packages.md](../specs/packages.md).

## Alternatives

- **A registry with version ranges and a solver.** There is nothing to index
  yet, and a plant wants the version it tested, not the newest that fits.
- **A reference resolved at build time**, or a Git submodule. The review
  would show a changed hash instead of a changed limit, and the site would
  need the network or a second checkout.
- **Packages that depend on packages.** Useful for a skid made of pumps, but
  it brings version conflicts. A project installs both.
- **A subdirectory of a repository as a source.** One repository per package
  gives its tags one meaning.
- **Namespaced types** (`acme.pump`). A second way to write a name in every
  reference; the prefix does the same within the present grammar.
- **Generating the PLC calls for each instance.** It would be a template
  language for ST, and wiring is where devices differ.
- **Running the package's scenarios during installation.** It would execute a
  stranger's logic before anyone read it; `iron test` does it when asked.
- **Signatures.** They need keys and someone to trust them. A commit and a
  hash pin what was reviewed.

## Trade-offs

- Every project carries copies, bench included, and a security fix reaches a
  site only when someone updates it.
- "One line per device" holds for SCADA; the PLC program still names each
  device's variables by hand.
- An update can leave the project invalid until it is corrected.
- The limits of 100 files, 256 KiB, 100,000 values, and 20 s, and those on what instances expand to, are guesses, not measurements.

## Revisit when

- A real package needs another package, or does not fit the limits.
- Several packages are published in one repository.
- There is something to index ([deferred.md](../business/deferred.md)).
- Out-of-process plugins ([extensions.md](../specs/extensions.md)) need to be
  installed: a manifest may name one, but it must not start on installation.
