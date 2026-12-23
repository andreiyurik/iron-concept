# Start Here

IRON describes an industrial site as text files in Git: tags, alarms, screens,
commands, PLC logic, and their tests. One program, `iron`, checks the files,
simulates the site, and runs it.

**Before you decide:** this is a prototype. It is tested on simulators and
software servers and has never run on a real PLC or a real site. What works and
what does not: [status](status.md).

## Use IRON

Follow the guides in this order. No controller is needed for any step except
connecting a device.

1. [Your first project](guides/first-project.md): install, run a simulated pump
   station, change it, test it.
2. [Connect a device](guides/connect-a-device.md): read a Modbus sensor and know
   that the numbers are right.
3. [A pump, and ten more](guides/a-pump-and-ten-more.md): describe equipment
   once, repeat it, give it a screen.
4. [Alarms and commands](guides/alarms-and-commands.md): tell a person what
   happened, and let a person act.
5. [PLC logic](guides/plc-logic.md): write and test Structured Text beside the
   tags.
6. [Run a site as a service](guides/quickstart.md): logins, history, start at
   boot.

**Never programmed a controller, or teaching it?** Do step 1, then
[five lessons](guides/learn/README.md) from a blinking lamp to a station with two
pumps.

| When you need it | Guide |
|---|---|
| Choose a computer and an adapter | [Hardware](guides/hardware.md) |
| Alarms on your phone | [Telegram](guides/telegram-notifications.md) |
| Use or publish a ready pump | [Packages](guides/packages.md) |
| Keep working in CODESYS or TwinCAT | [CODESYS](guides/codesys.md) |
| Let an AI agent write the project | [Working with an agent](guides/working-with-an-agent.md) |
| Several people, or an agent, change one site | [Share a site](guides/share-a-site.md) |
| Save the data of a site and get it back | [Backup](guides/backup.md) |
| Add a program of your own: a calculation, a report, a sensor | [Extend IRON](guides/extend-iron.md) |
| Something is wrong on a running site | [Reading the logs](guides/reading-the-logs.md) |

A word you do not know is in the [glossary](glossary.md). Complete projects to
copy from are in [examples](../examples/).

**Coming from Ignition, WinCC, TIA Portal, or CODESYS?** Read where they are
better in the [honest comparison](vision/honest-comparison.md) first.

**An AI agent working on a site's project?** Run `iron agent mcp`, or read the
`AGENTS.md` that `iron new` puts in the project. You do not need this
repository.

## Change IRON itself

[CONTRIBUTING.md](../CONTRIBUTING.md) has the map of the repository, the
reading order for a developer, and the ways to help without writing Rust. The
specifications there describe how IRON must behave; you do not need them to
use it.
