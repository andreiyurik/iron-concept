---
status: proposed
type: decision
---

# ADR 0027 — Requirement Traceability From Test Names, and One Check Command

## Context

IRON's code is written mostly by language models, so a rule holds only if
a gate enforces it ([operations.md](../specs/operations.md#engineering-gates)).
`REQ-OPS-011` asks that an implemented requirement be named by a test, but
nothing read test names: a requirement could ship untested, a test could
name an identifier that does not exist, and "no test names it" could not
tell a gap from a plan. The commit gates were two lists, in `AGENTS.md` and
the workflows, that had drifted, and an agent had to read pages of cargo
output to find the failing line.

## Decision

1. **A requirement is implemented if and only if a real test names it.**
   Names are read from:
   - Rust `fn req_…` in `crates/` and `fuzz/`, only with a test attribute
     (`#[test]`, any `…::test`) directly above and no `#[ignore]`;
     comments and strings are removed first; a `req_` function that is not
     a live test fails as misleading;
   - Playwright titles in `ui/e2e/*.spec.ts`: `test(…)`, `test.step(…)`
     inside a test, and a `describe` holding a live test; anything skipped
     (`test.skip`, `test.fixme`, `describe.skip`, a `test.skip()` call)
     counts for nothing;
   - a conformance vector, only through a Rust test that reads the file and
     names the identifier itself — never through a reader named for some
     other identifier of the same spec;
   - for level `ci` only, a `test_req_…` in `scripts/tests/` asserting the
     gate exists; a mention in a workflow, script, or comment counts for
     nothing, and a script test naming another level fails.
2. **A test name lists identifiers, then describes.** After `req_`, a
   three-letter prefix, then three-digit numbers; `_to_` is an inclusive
   range; a new prefix, with or without another `req_`, switches spec
   (`req_alm_005_to_008_…`, `req_ntf_014_017_…`, `req_api_009_req_sec_003_…`).
   The first other token starts the description. A range spans at most
   eight identifiers within one spec.
3. **What is not implemented is marked beside its identifier:** `pending`
   (not built) or `untested` (built, test owed). `review` and `field`
   requirements are exempt; a design note is `review`, never `untested`.
   The generated index (`docs/requirements.md`) shows each status and
   everything that names it — one table.
4. **`untested` is a ratchet:** `scripts/untested-baseline.txt` lists the
   markers; an unlisted marker fails, and so does a listed identifier no
   longer marked, so the list only shrinks.
5. **`scripts/traceability.py` fails** on a requirement neither named nor
   marked, a marked one that is named, and a name with an unknown,
   undefined, or malformed identifier. It prints one summary line and the
   failures.
6. **One entry point, `scripts/check`, in Python.** It runs every gate in
   order, stops at the first failure, prints one line per step with its
   time, then the failing step's tail without cargo's progress lines.
   `--fast` skips `cargo test`, `--fuzz` adds the fuzz workspace, `--ci`
   verifies the index instead of rewriting it and builds `--locked`. The CI
   check job runs `scripts/check --ci` and nothing else; the parallel jobs
   (aarch64, diagslave, dependencies, fuzz, e2e) stay.

## Alternatives

- **`cargo xtask check`** — a crate that only runs commands, mostly Python ones, and must compile first.
- **A POSIX shell script** — timing, filtering, and tails are more code and harder to change in shell.
- **Status from tests only, no marker** — CI could not fail on an unbuilt requirement without failing on every planned one.
- **A separate traceability file** — two generated tables keyed by the same identifiers drift.
- **Only `pending`** — eight built but untested requirements would be marked falsely or keep CI red.

## Trade-offs

- Only the naming convention counts: a test proving a requirement under
  another name does not count until renamed.
- A vector runner's name carries every requirement its file proves, so it
  can be long; a runner that skipped cases would still hide that, and
  today's runners assert every case.
- A `ci` script test reads workflows as text: it proves the step is there,
  not that GitHub runs it as written.
- The scanners are regular expressions, not compilers: an unusual test
  macro or a computed title is not seen.
- The index changes with every renamed test, so parallel PRs regenerate it
  on rebase; the initial markers were a reviewed judgment per requirement.

## Revisit when

- The `untested` baseline does not shrink over several releases: fail on
  every `untested` marker instead.
- A second test language appears: add its naming form to the scanner and
  this record.
- `scripts/check` needs a build matrix or caching: reconsider the CI split,
  not the local entry point.
