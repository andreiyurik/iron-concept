---
status: proposed
type: decision
---

# ADR 0049 — Device types expand in the configuration model

## Context

[device-types.md](../specs/device-types.md) described types before anything
used them. Writing a pump station, a greenhouse zone, and 40 pumps with them
settled what the draft left open or had wrong, and where expansion lives.

## Decision

- **Expansion is a step of `iron-config` before validation.** Each instance
  becomes ordinary tag and command nodes that pass the existing validator.
  The runtime, manifest, simulator, historian, and Command Service see
  nothing new.
- **Every expanded node remembers its origin**: the line that wrote it, and
  the override that touched it. Diagnostics on expanded nodes are held until
  all instances are checked, then grouped by origin. An error all instances
  share is the type's; an error only some have is theirs.
- **An error already reported stays reported once.** A value that could not
  be substituted is marked, and later complaints about it are dropped.
- **Overrides and inheritance are one merge**, JSON Merge Patch (RFC 7386)
  over the subset: mappings merge, values replace, `null` removes. A real
  site always has the one pump without a pressure transmitter.
- **Rules belong to a type.** They are fields of a command, so they expand
  with it at no cost, and start/stop on level is what a pump type is for.

What changed against the draft:

- The `type:` line in the type's file is gone: it repeated the file's name.
- Parameters may declare a type and a description, so an error says
  "expected integer" at the instance instead of a bad address in the type.
- A computed number is rounded to 12 significant digits (`13.2`, not
  `13.200000000000001`) and a negative one is parenthesized only after a
  minus sign, since `sine:(-5):20:60s` is not a generator.

## Alternatives

- **Expand to text and validate the text** — loses the line to fix, which is
  where such systems fail their users.
- **Expand in `iron-core`** — the runtime depends on `iron-config` only
  ([ADR 0029](0029-config-model-crate.md)) and would not see the result.
- **Location only in the message, always pointing at the type** — wrong for
  the commonest error, one bad address among 40.
- **Defaults that compute from other parameters** — needs an order of
  evaluation; the expression goes into the field instead.
- **`--starter` as a live link to a shipped library** — an upgrade of IRON would
  change a plant; a copy in Git does not.

## Trade-offs

- With a single instance, an error in a substituted value points at the type
  even when the parameter is at fault; the message names the instance.
- An instance is an area, so 40 pumps are 40 areas: right for faceplates and
  context packs, long for an edge's list of areas in `deploy.yml`, which is
  not built.
- A value that starts with `{…}` must be quoted, because YAML reads it as a
  mapping. The error says so.

## Revisit when

- Edge ownership is configured and listing areas by hand hurts.
- A site needs types made of types (a skid holding three pumps).
