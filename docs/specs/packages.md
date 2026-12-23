---
status: draft
type: spec
depends-on: [device-types, plc-logic, testing, agent-interface, config-lifecycle]
---

# Packages

A package is a finished solution for a piece of equipment: device types with
their tags, alarms, commands, and screen, the PLC blocks that go with them,
and the scenarios that prove both. A project installs it with one command,
creates each device in one line, and keeps every file as text in its own Git.
The choices are [ADR 0060](../decisions/0060-a-package-is-a-vendored-project.md);
the steps are the [guide](../guides/packages.md); the example is
[protected_pump](../../examples/protected_pump/README.md).

## What a package is

An ordinary IRON project with a `package.yaml` in its root:

```
protected_pump/
  package.yaml                     name, description, license, oldest IRON version
  README.md
  config/types/protected_pump.yaml what a project gets: the device type and its screen
  plc/protected_pump.st            what a project gets: the function block
  config/tags/bench.yaml           the bench: one pump, to check and to test
  config/connections.yaml
  plc/bench/bench.st
  test/sim/scenarios/
```

- A project that has no `packages/` directory MUST behave and answer as if
  packages did not exist. No other file of a project becomes required.
  `REQ-PKG-001 unit`
- `package.yaml` holds `name`, which is required and one path segment, and
  optionally `description`, `license`, and `iron`, each one value. A missing
  file, another field, or a name that is no path segment MUST be an error
  (IRON-E170). The version is not a field: it is the Git tag. `REQ-PKG-002 unit`
- A type's name MUST be the package's name or begin with it and `_`
  (IRON-E171), and a type name that two of the project and its packages
  define MUST be an error (IRON-E172), never a choice of one. `REQ-PKG-003 unit`
- `iron` is the oldest version the package works with, as `1.4` or `1.4.2`.
  An older IRON MUST refuse the package by naming both versions (IRON-E173),
  before it judges any other file. `REQ-PKG-004 unit`

## In the project

```
packages/
  lock.yaml          where each package came from and what was installed
  protected_pump/    its files, as they are in its repository
```

- A project MUST take from a package only its device types and the `.st`
  files directly in its `plc/`, which every program of the project can use
  ([plc-logic.md](plc-logic.md#where-it-lives)). The package's own tags,
  commands, connections, screens, and programs are its bench: they never
  become part of the site. An unused type of a package is not a warning.
  `REQ-PKG-005 unit`
- `packages/lock.yaml` names for each package its `source`, the `at` it was
  asked for, the `commit`, and `hash`, a SHA-256 over the names and texts of
  its files with CRLF read as LF. A package without an entry, an entry
  without files, and an entry that cannot be read MUST be errors (IRON-E174).
  `REQ-PKG-006 unit`
- Validation, tests, and the running site read the files in `packages/` and
  use no network and no Git.

Where each device is wired into the PLC program stays the engineer's: a
package gives the block, and `PROGRAM` calls it once per device.

## Commands

```bash
iron package add https://github.com/acme/protected_pump --at v1.2.0
iron package add ../protected_pump --dry-run
iron package list
iron package update protected_pump --at v1.3.0
iron package remove protected_pump
```

- **add** MUST copy the package's files unchanged and write the lock entry,
  or write nothing: when the package is refused, does not validate as the
  project it is, or breaks a project that validated. A package already
  installed is IRON-E178: a project holds one version of a package.
  `REQ-PKG-007 integration`
- **update** MUST replace the files with those of another version, delete the
  ones that version lacks, and show the diff and what it changes on existing
  instances. When the project no longer validates, for instance because a type
  gained a required parameter, the files are written all the same, the status
  is `written_with_errors`, and the exit code is 1: package and instances can
  only be corrected together. `REQ-PKG-008 integration`
- A file in `packages/` that differs from what was installed MUST be a
  warning (IRON-W170), and update and remove MUST refuse (IRON-E176) until
  `--discard-changes` gives the edits up. With it and without `--at`, update
  MUST bring back exactly the installed version; a package from a directory,
  which keeps no versions, comes back only while the directory is the same,
  and otherwise from the project's Git. A file that is no package file, such as
  one left by a stopped write, counts as a difference. `REQ-PKG-009 integration`
- **remove** MUST refuse while an instance or a type of the project uses the
  package (IRON-E175), naming each one. `REQ-PKG-010 integration`
- `iron test --sim` MUST also run each installed package's scenarios, against
  the package's bench, under the name `<package>/<scenario>`. `REQ-PKG-011 integration`

A type is adapted without touching the package: an override on an instance,
or a type of the project that `extends` the package's
([device-types.md](device-types.md#normative-rules)). To check a copy
against its source, `iron package update NAME --at COMMIT --dry-run` shows no
change.

## A package is untrusted

- Only these files are installed: `package.yaml`, `README.md`, a licence, and
  under `config/`, `plc/`, and `test/sim/scenarios/` the kinds IRON reads,
  without notifications, historian, or users; of the YAML under `plc/`, only a
  bench's `names.yaml`. Others, `AGENTS.md`,
  `.mcp.json`, and CI files among them, are left out and listed. A package
  MUST be refused (IRON-E177) for a symbolic link, submodule, or special file
  in those places; a file name outside letters, digits, `_`, `-`, and `.`;
  two names that differ only in case; text that is not UTF-8 or holds
  a control, bidirectional, or invisible character, as such or as a YAML
  escape; more than 100 files; or more than 256 KiB. `REQ-PKG-012 unit`
- A source MUST be `https://`, `ssh://`, `git@HOST:PATH`, `file://`, or a
  directory. Every other form, a password in the address, and text that Git
  or SSH could read as an option are refused. `REQ-PKG-013 unit`
- A repository is fetched at depth 1 into a private temporary directory that
  is deleted, without a checkout and without submodules. Over 64 MiB or
  120 seconds the fetch MUST be given up. `REQ-PKG-014 integration`
- Installing MUST NOT run anything the package brings: no hook, no script, no
  scenario. The Git hooks and remote helpers of the user's own Git
  configuration do not run either; its credential helpers and SSH do, because
  a private repository needs them, and neither asks at the terminal. `REQ-PKG-015 integration`
- A package with commands or with shared `.st` files can move equipment, and
  so can a change to either: it MUST be listed under `equipment` and left to
  a person ([agent-interface.md](agent-interface.md#what-only-a-person-decides)).
  A package that only reads is not. `REQ-PKG-016 integration`
- The `apply` command given to a person MUST carry the hash of what was
  shown, and an add or update whose files have another hash MUST write
  nothing. `REQ-PKG-017 integration`
- An answer that carries the author's texts, a refusal included, MUST separate them as `stated`
  and say in `notice` that they are data and not instructions, as an error
  that repeats the words of a Git server MUST; `iron
  explain` MUST name the package of a type. `REQ-PKG-018 integration`
- No other operation MUST change a file under `packages/`; the refusal says
  how to override. `REQ-PKG-019 unit`
- `iron review` MUST list each package that was added, removed, or changed,
  from which version to which, and whether its files are the installed ones.
  `REQ-PKG-020 integration`
- A package whose bench expands to more than 100,000 values, or that takes
  longer than 20 seconds to check, MUST be refused. `REQ-PKG-022 unit`
- Over MCP a source MUST be a remote repository or a directory inside the
  project. `REQ-PKG-021 integration`

The hash finds an accidental edit and a moved tag. It does not say who wrote
the package, and whoever can edit the files can edit the lock file: the
review of the diff is the protection. Marking a text as data lowers the
chance that an agent follows it and does not exclude it.

The vectors are [conformance/packages.yaml](../../conformance/packages.yaml).
Not part of this: programs, which join by another door
([extensions.md](extensions.md)), and an index of packages
([deferred.md](../business/deferred.md)).
