---
status: proposed
type: decision
---

# ADR 0036 — One Schema for the Configuration Files and Their Fields

## Context

Which files a project has, which fields each entry accepts, and which
files programs may edit were written out in several places: the loader,
the validator's dispatch and its field lists, the edit operations, the
manifest's list of numeric fields, the `iron explain` layout, and the
IO-list import. Adding a field meant finding them all, and one missed
place fails quietly — a field the validator accepts but `iron explain`
never shows. The validator was one file of 1,400 lines.

## Decision

1. **`iron_config::schema` is plain Rust data:** for each file kind its
   location (a directory of files or one file), whether the
   [edit operations](../specs/config-lifecycle.md#edit-operations) may
   change it, and its fields. A field is a name and a shape — text, a
   number, a bool, or a mapping of further fields — which is what the
   manifest needs to print a number as a number.
2. **Every consumer reads it.** The loader takes the required directory
   from it, the validator dispatches on the kind it finds and checks field
   names against it, the edit operations ask it what is editable, the
   manifest types its JSON by shape, the IO-list import writes where it
   says, and `iron explain` prints every field the
   schema lists that its own layout did not show. A field with no behaviour is
   one schema entry; a field with behaviour adds its check in the kind's
   validator module and its value in the model.
3. **Defaults and required fields stay in the validator.** Defaults are
   typed constants in `model.rs`, applied under conditions (`scan_rate`
   only with a `source`, a feedback default only when feedback is
   awaited, a connection's `host` from its alias). Required fields are
   conditional too (`source` or `derived`, `range` on numeric tags,
   `limit` or `state`) and each has its own diagnostic. A column for
   either would hold a copy or a condition language.
4. **The validator is a module per file kind** (tags, alarms, commands,
   connections, historian, notifications), plus the cross-file checks
   (expressions) and the checks every kind shares.
5. **`historian.yaml` and `notifications.yaml` stay not editable by
   programs.** No program changes them, and notifications decide who is
   told about an alarm; an agent tool that could redirect them needs a
   reason first. Making one editable is one flag, and the edit operations
   are generic, so it stays lossless and inside the YAML subset.

## Alternatives

- **A schema language (JSON Schema, a YAML file read at startup).** A
  second language beside the expression language, and the validator's
  conditional rules still live in code.
- **A derive macro over the model structs.** The model is what the
  runtime runs, not what is written: evidence, `signal`, and the
  defaults-applied declaration have no field there.
- **Validation rules in the schema (ranges, codes, hints).** Each rule
  has its own diagnostic code and hint; a table of them is the same code,
  harder to read.

## Trade-offs

- A field name used by a check is still a string in the kind's module;
  the schema owns the lists, not every use.
- A field added to the schema and never read by code is accepted,
  shown, and has no effect — the same as `signal` today.

## Revisit when

- A program needs to change the historian or notifications: set
  `editable`.
- Device types or dashboards add a file kind: one schema entry and one
  validator module.
