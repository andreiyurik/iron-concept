---
status: draft
type: guide
---

# Test First, on IRON Itself

For a person or an agent that changes IRON's own code. To test your plant's
project, read [Your first project](first-project.md#6-test-it-and-save-the-change).

A wrong conversion misleads an operator, and a wrong limit misses a real event. So
what is right is written down before the code that does it, three times: a sentence
in a spec, a case that a machine can read, and a test that names the sentence.

## The cycle

1. **Find the requirement.** Every MUST in [the specs](../specs/) has a number. If
   the behavior you want has none, write the sentence first and run
   `python3 scripts/requirements.py`, which gives it one.
2. **Write the case.** Behavior with inputs and outputs belongs in
   [`conformance/`](../../conformance/README.md), as data. This one says that a
   small change is published when it crosses an alarm limit:

   ```yaml
   steps:
     - { t: 1, value: 179.9, quality: GOOD, publish: false }
     - { t: 2, value: 180.2, quality: GOOD, publish: true, requirement: REQ-EDG-003 }
   ```

   Anything else is a test in the crate, with the number in its name:
   `req_sec_005_a_role_is_permitted_exactly_when_it_is_at_least_the_actions_minimum`.
3. **See it fail**, for the reason you expect. A test that has never failed has
   proved nothing.
4. **Write the least code that passes.** Then clean up under the test's protection.
5. **Run the checks:** `scripts/check --fast`, and `scripts/check` before a pull
   request. They fail on a requirement that no test names and
   that is not marked `pending` or `untested`.

If a case and the code disagree, the spec decides which is wrong. A case is never
changed only to make a test pass.

## Where a test belongs

| What you change | Test | Run |
|---|---|---|
| Rules without input and output: quality, deadband, alarms, roles | `crates/iron-domain/tests/`, on the conformance cases | `cargo test -p iron-domain` |
| A check of the project's files | `conformance/validate.yaml` | `cargo test -p iron-config` |
| A driver | `crates/iron-drivers/tests/`, against a device inside the test and a server that someone else wrote | `cargo test -p iron-drivers` |
| Server, commands, storage | the crate's `tests/`, on real SQLite stores | `cargo test -p iron-command` |
| A screen | `ui/e2e/`, in a real browser on the built program | `cd ui && IRON_BIN=../target/debug/iron npm run e2e` |

The tests against foreign servers are skipped unless a variable names the server,
`IRON_DIAGSLAVE` for example; CI runs them all. The browser tests need the built UI
and program first, and `npx playwright install chromium firefox` once.

Time is passed in, never read from the clock, wherever a rule depends on it. So a
test of a one-hour delay does not wait an hour.

A helper that two test files need goes into `crates/iron-testkit`. The levels, the
fuzzing, and the long unattended run are in [Testing](../specs/testing.md).
