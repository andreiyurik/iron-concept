# Contributing to IRON

IRON is a working prototype that has never met a real plant. Two kinds of help
matter most: someone who knows the plant floor, and someone who can prove or
break one requirement with a test.

To use IRON rather than change it, begin at
[docs/START-HERE.md](docs/START-HERE.md).

## Ways to help

You do not need Rust for the first four.

| You have | What helps | Start with |
|---|---|---|
| Plant experience | Tell us what is wrong or missing | [An issue](https://github.com/andreiyurik/iron-concept/issues): what you did, what you expected |
| A Modbus, S7, OPC UA, or MQTT device | Try to read it. `iron probe` reads a Modbus device and never writes to it | [Connect a device](docs/guides/connect-a-device.md) |
| CODESYS or TwinCAT | Open an exported program and tell us what happened | [CODESYS](docs/guides/codesys.md) |
| Equipment you know well | A package: a device type with its screen, logic, and tests | [Packages](docs/guides/packages.md) |
| Rust, Svelte, or Python | One requirement marked `pending` or `untested` | [The specs](docs/specs/), then the rules below |

A program of your own, in any language, can work beside IRON without changing it:
[Extend IRON](docs/guides/extend-iron.md).

## Build and check

You need the Rust toolchain ([rust-toolchain.toml](rust-toolchain.toml) selects
the version), Node 22, Python 3, and a C compiler.

```bash
(cd ui && npm ci && npm run build)
cargo build
scripts/check --fast     # the repository's own checks, without the full tests
scripts/check            # the same with them; run it before a pull request
```

CI adds the browser tests, the package on Debian and Ubuntu, the dependency
check, and the protocol servers.

The rules for code, specs, and tests are in [AGENTS.md](AGENTS.md). They are
the same for people and agents. The three that surprise people:

- The spec comes first. Behavior is a numbered requirement, and a test names it.
- Code carries no comments. Names, types, and tests carry the meaning.
- Every performance number is a cited external benchmark or labeled a
  **target**; IRON has no published measurement of itself yet.

A decision with lasting consequences gets a record:
[how to propose one](docs/decisions/README.md).

## Find your way

Read [architecture](docs/specs/architecture.md), then
[READ/WRITE separation](docs/specs/read-write-separation.md), then the spec of
the part you want to change. What each crate does is in
[AGENTS.md](AGENTS.md#code).

| Folder | Holds |
|---|---|
| `crates/`, `ui/` | The program and its browser interface |
| `docs/guides/` | For users: one task per page |
| `docs/specs/` | How IRON must behave; every MUST has a number ([index](docs/requirements.md)) |
| `docs/decisions/` | Why it is built this way, one decision per file |
| `docs/vision/`, `docs/business/` | [The problem](docs/vision/problem.md), [what we believe](docs/vision/beliefs.md), [for whom](docs/vision/personas.md), and [what waits](docs/business/deferred.md) |
| `conformance/` | Inputs and required outputs that tests read ([README](conformance/README.md)) |
| `examples/` | Complete projects that must always be valid |

From web development? Most habits transfer:

| Rails | IRON | The difference |
|---|---|---|
| Model | Tag | One value with quality, time, and history |
| Model method | Derived tag | A formula checked before it runs, not code |
| View | Dashboard, mimic | Shows values and never computes them |
| Controller action | Command | Authorized, journaled, and the only way to write |
| Active Record | Tag engine and historian | Live state and time series, not CRUD |

Documentation has one topic per file and one place per fact: link, do not copy.
A word means what the [glossary](docs/glossary.md) says. How we work test-first
on IRON itself: [the cycle](docs/guides/tdd.md).

## Language and conduct

Files are in English. Issues may be in English or Russian.

Be respectful. An automation engineer has seen failures a developer would not
imagine, and a developer has habits that make a plant easier to maintain.
Listen first.
