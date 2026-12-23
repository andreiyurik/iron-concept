use iron_core::ops::{self, Group};
use std::fmt::Write;

pub struct Command {
    pub name: &'static str,
    group: Group,
    summary: &'static str,
    detail: &'static str,
}

const GROUPS: [(Group, &str); 7] = [
    (Group::Start, "Start"),
    (Group::Describe, "Describe the plant"),
    (Group::Check, "Check it"),
    (Group::Run, "Run it"),
    (Group::Operate, "Look at a running site"),
    (Group::Agents, "Work with an AI agent"),
    (Group::Itself, "About iron itself"),
];

const COMMANDS: [Command; 10] = [
    Command {
        name: "new",
        group: Group::Start,
        summary: "make a project in a new directory",
        detail: "Usage:
  iron new NAME [--template blank|greenhouse|pump_station|boiler]

Makes the directory NAME with a project that already validates and runs under `iron dev`
with no device attached, and starts a Git repository in it unless NAME is inside one.
Nothing is committed: the first commit is yours.

Templates:
  blank          one simulated tag (the default)
  greenhouse     two zones, a vent with a rule, grow lights on a schedule
  pump_station   a pump as a device type, a tank, a screen with a process picture
  boiler         one boiler with a setpoint an operator may move",
    },
    Command {
        name: "dev",
        group: Group::Start,
        summary: "run it on the simulator with a live dashboard; a saved file is applied at once",
        detail: DEV,
    },
    Command {
        name: "server",
        group: Group::Run,
        summary: "run the site: acquisition, history, alarms, commands, and the dashboard",
        detail: "Usage:
  iron server [--role all] [--project DIR] [--port 4000 | --listen 127.0.0.1:4000] [--tls-cert FILE --tls-key FILE]
              [--data-dir DIR] [--sim [--set TAG=GENERATOR]...] [--log LEVEL]

Runs the site in one process, on http://127.0.0.1:4000 unless told otherwise. Stop it with Ctrl-C.

Who may use it:
  Every request needs a login: make users with `iron user`. Only under --sim on loopback does a
  request without one act as `local`, an admin.
  --listen 0.0.0.0:4000 serves the LAN, over HTTPS only: with --tls-cert and --tls-key, else with a
  self-signed certificate made once in the data directory's tls/, its fingerprint printed at every start.

Options:
  --project DIR          the project (default: the current directory)
  --data-dir DIR         history, alarms, users (default: $IRON_DATA_DIR, else /var/iron)
  --sim                  read only the simulator (sim:// sources and each tag's `simulate:`) and send commands to it
  --set TAG=GENERATOR    with --sim: simulate one more tag
  --log LEVEL            the process log on stderr, one line per event: off, error, warn, info, debug, trace
                         (default: $IRON_LOG, else info); under systemd: journalctl -u iron

With config/notifications.yaml alarms also go to Telegram: export the bot's token as
IRON_TELEGRAM_TOKEN first, and IRON_PING_URL for a dead-man's switch.",
    },
    Command {
        name: "user",
        group: Group::Run,
        summary: "add, list, change, and remove the people who may log in",
        detail: "Usage:
  iron user add NAME --role viewer|operator|engineer|admin
  iron user passwd NAME
  iron user role NAME ROLE
  iron user remove NAME
  iron user list
  each with [--data-dir DIR] [--password-stdin]

Run it on the server's host as the service's user; the first user is `iron user add NAME --role admin`.
Users are kept in auth.db in the data directory, found as `iron server` finds it. A password is typed
twice without echo, or read once from standard input with --password-stdin. A running server sees a
change at its next request.",
    },
    Command {
        name: "token",
        group: Group::Run,
        summary: "make, list, and revoke read-only tokens for programs",
        detail: "Usage:
  iron token add NAME | revoke NAME | list [--data-dir DIR]

Run it on the server's host. A token reads the site as a viewer and can do nothing else. It is printed
once, when it is made.

`iron site` and `iron agent mcp` take the token from $IRON_SITE_TOKEN or the file $IRON_SITE_TOKEN_FILE
names, the address from $IRON_SITE_URL, and a self-signed certificate from $IRON_SITE_CERT.",
    },
    Command {
        name: "backup",
        group: Group::Run,
        summary: "save the site's data in one file while it runs",
        detail: "Usage:
  iron backup FILE [--data-dir DIR] [--overwrite]

Saves the history, alarms, command journal, users, and certificates of a site in FILE. The site keeps
running. The file is read back and checked before it gets its name, so a FILE that exists is whole.

  the installed service     sudo iron backup /media/usb/farm.tar
  a site you start by hand  iron backup farm.tar --data-dir DIR

The configuration is not in it: config/ is text you keep in Git. FILE holds password hashes; only you can
read it. It is a plain tar file. An existing FILE is replaced only with --overwrite.

The data directory is --data-dir, else $IRON_DATA_DIR, else /var/lib/iron where the package is installed,
else /var/iron.",
    },
    Command {
        name: "restore",
        group: Group::Run,
        summary: "bring a site's data back from a file made by iron backup",
        detail: "Usage:
  iron restore FILE [--data-dir DIR] [--project DIR]

Checks FILE, then puts its data in place in one step. Stop the site first:

  the installed service     sudo systemctl stop iron
                            sudo iron restore /media/usb/farm.tar
                            sudo systemctl start iron
  a site you start by hand  iron restore farm.tar --data-dir DIR

A damaged FILE, or one from a newer iron, is refused and nothing changes. The data that was there is kept
beside it as DIR.before-restore-TIME; delete it when you no longer need it. No command and no phone message
from before the backup is sent again. The configuration is compared with the one in --project (default: the
service's project, else the current directory), and never changed.",
    },
    Command {
        name: "agent",
        group: Group::Agents,
        summary: "serve the project to an agent over MCP, or print the conventions it needs",
        detail: "Usage:
  iron agent mcp [DIR] [--allow-equipment-changes]
  iron agent skill

mcp    serves the commands that describe, check, and read as MCP tools over stdio; the .mcp.json of a
       new project starts it. A change that can move equipment is not written but answered as a proposal
       for a person, unless a person starts the server with --allow-equipment-changes.
skill  prints the conventions `iron new` writes as AGENTS.md.",
    },
    Command { name: "version", group: Group::Itself, summary: "print the version", detail: "Usage:\n  iron version" },
    Command {
        name: "help",
        group: Group::Itself,
        summary: "this list, or everything about one command: iron help COMMAND",
        detail: "Usage:\n  iron help [COMMAND]",
    },
];

const DEV: &str = "Usage:
  iron dev [--project DIR] [--port PORT | --listen ADDR:PORT] [--tls-cert FILE --tls-key FILE] [--data-dir DIR]
           [--set TAG=GENERATOR]... [--log LEVEL]

What it does:
  Runs what `iron server --role all --sim` runs — acquisition, history, alarms, and the
  dashboard on http://127.0.0.1:4000 — with the simulator as the only source: no device
  connection is ever opened. A tag reads its `simulate:` generator (or its sim:// source);
  a tag with neither has no value, and the start says how many there are. A `simulate:` may
  also be follow, integrate, or calc, which read other tags, so a running pump can draw a tank down.
  It watches config/ and test/sim/scenarios/. A saved file that validates is applied
  live: the dashboard reconnects and shows the change, history and alarm state are kept;
  a change of screens alone (config/dashboards/, config/mimics/, or the editor at
  /#/edit/<name>) is swapped in place, with nothing restarted and no reconnect.
  A file with errors is not applied: the site keeps the last good configuration and the
  diagnostics (code, file:line, hint) appear in the browser and here.
  Commands from config/commands/ can be sent from the dashboard: the simulator holds the
  written value and the command's feedback tag moves to it, so you see the whole loop —
  sent, executed, confirmed or failed — and every request in the command journal
  (GET /api/v1/commands). No device is ever written. A command's rules act on the
  simulated values as they would on the real ones, and its schedules on this machine's
  local time; take one in manual from the dashboard.

Options:
  --project DIR          the project (default: the current directory)
  --port PORT            listen on 127.0.0.1:PORT (default 4000)
  --listen ADDR:PORT     listen on ADDR; off loopback the site is served over HTTPS and every
                         request needs a login, as under `iron server`; the warning at
                         start prints the `iron user add` that writes this data directory
  --tls-cert FILE        with --tls-key FILE: the certificate for a listener off loopback
                         (default: a self-signed one made once in the data directory's tls/)
  --data-dir DIR         history and alarm state (default: DIR/.iron, ignored by Git)
  --set TAG=GENERATOR    simulate TAG with GENERATOR for this run, such as
                         --set zone_1.air_temperature=sine:30:42:60s
                         generators: sine:<min>:<max>:<period>, walk:<start>:<step>[:<min>:<max>],
                         step:<before>:<after>:<at>, cycle:<dwell>:<v1>:<v2>[:<v>…]
  --log LEVEL            the process log on stderr: off, error, warn, info, debug, trace
                         (default: $IRON_LOG, else warn — this terminal already narrates
                         what info would say; `iron server` defaults to info)
  --scenario NAME        not implemented yet; run scenarios with `iron test --sim`
  --plant                not implemented yet

Exit codes: 0 stopped cleanly, 1 the project has errors at start, 2 environment error.";

#[must_use]
pub fn overview() -> String {
    let mut out = String::from("iron — industrial automation as text in Git\n");
    for (group, title) in GROUPS {
        let _ = writeln!(out, "\n{title}");
        let of_project = ops::OPERATIONS.iter().filter(|op| op.group == group).map(|op| (op.name, op.summary));
        let of_program = COMMANDS.iter().filter(|c| c.group == group).map(|c| (c.name, c.summary));
        of_program.chain(of_project).for_each(|(name, summary)| _ = writeln!(out, "  iron {name:<9} {summary}"));
    }
    out.push_str("\nEverything about one: iron help COMMAND, or iron COMMAND --help\n");
    out
}

#[must_use]
pub fn of(name: &str) -> Option<String> {
    let operation = ops::find(name).map(ops::Operation::help);
    operation.or_else(|| COMMANDS.iter().find(|c| c.name == name).map(|c| format!("iron {name} — {}\n\n{}\n", c.summary, c.detail)))
}
