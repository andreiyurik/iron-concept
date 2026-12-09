---
status: proposed
type: decision
---

# ADR 0033 — Evidence: a Configuration Fact Names the Document It Comes From

## Context

A site's facts — a register address, a range, an alarm limit, a byte
order — come from device manuals, the IO list, the design documentation,
and scans, and otherwise from someone's memory. An agent that builds a
project from those documents makes claims a person must check, and a
person can check a claim only against its source. Adding a field later
would mean migrating projects written meanwhile, so the shape is decided
now. The first sites are in the CIS: documents are often in Russian,
filed by document code and sheet number, scanned without a text layer,
or spreadsheets. The rules are in
[config-lifecycle.md](../specs/config-lifecycle.md#evidence-where-a-fact-comes-from).

## Decision

1. **One optional mapping, `evidence`, with `document` (required), `at`,
   and `quote`,** on a tag, an alarm, a command, and a connection. Every
   value is a plain scalar, kept as written in any language.
2. **`at` is free text** (`p. 47`, `sheet 'Pump station', row 112`,
   `sheet 5, item 3`). One field covers a PDF, a workbook, drawings, and a
   scan; it is read by a person or an agent, never parsed by IRON.
3. **`document` is where a reader finds it:** a path relative to the
   project root, a URL, or the code a paper archive files it under. Where
   documents are stored is the project's choice; a large PDF need not be
   in Git.
4. **The validator checks the shape only and never opens the document.**
   It reads the files under `config/`, and a deployed target holds no
   documents, so a missing one is no diagnostic.
5. **`quote` is at most 200 characters,** counted as Unicode characters.
   It is a check against the source, not a copy of it; a scan has none.
6. **Evidence reaches only the manifest.** The validator records it in the
   declaration, as written; no typed runtime struct holds it, so nothing
   that runs or writes can read it. `iron explain <ref>`, `--effective`,
   and `--manifest` show it; the area pack omits it and gives a count,
   because the pack is an agent's default context.
7. **The IO-list import fills it:** the file's project-relative path, or
   its name alone when it lies outside the project, and
   `sheet '<name>', row <n>` for each imported tag.

## Alternatives

- **A list of records.** Most entries cite one source; accepting a list as
  well as a mapping later is additive.
- **Structured locators (`page`, `sheet`, `row`, `cell`).** A key per
  document kind is a second schema; none fits a drawing set or a scan.
- **A missing document as an error.** Every deploy to a target would fail.
- **A missing document as a warning.** It fires on every target and
  teaches people to ignore warnings.
- **A checksum of the document.** It needs the file at validate time;
  adding `sha256` later is additive.
- **Documents only inside the project.** Puts large binaries in Git, and
  excludes archives filed by code.
- **Evidence on every field** (`range_evidence`, …). Doubles the schema;
  the alarm and the entry are the units a person checks.

## Trade-offs

- Free text cannot be checked by IRON: `at: p. 470` for a 50-page manual
  passes. The check is the reviewer's.
- An entry citing two documents names one, or the shared one in `at`.
- Editing evidence changes the file hash, so `iron dev` reloads and a
  deploy is due, as for a `description`.
- Imported tag files grow by three lines per tag.

## Revisit when

- Entries routinely need two sources: accept a list of records as well.
- A substituted document misleads a review: add an optional `sha256`.
- A verification status per signal is specified: it reads `evidence` and
  may need a stable locator.
