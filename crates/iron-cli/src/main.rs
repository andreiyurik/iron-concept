use iron_config::diag::plural;
use iron_config::visible::{one_line, visible};
use iron_core::ops::{self, Cli, EquipmentChanges, Kind, Operation};
use iron_core::{io_list, scaffold};
use iron_runtime::process_log;
use serde_json::{Map, Value as Json};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const OTHER_USAGE: &str = "  iron new NAME [--template blank|greenhouse|pump_station|boiler]
      scaffold a project in a new directory NAME: blank (the default) is one simulated tag;
      greenhouse, pump_station, and boiler are small sites with simulated tags, alarms,
      one command, and a test scenario, live under `iron dev` with no device attached
  iron dev [--project DIR] [--port 4000 | --listen 127.0.0.1:4000] [--data-dir DIR] [--set TAG=GENERATOR]... [--log LEVEL]
      run the site on the simulator with a live dashboard, and apply every saved
      change to config/ without a restart; `iron dev --help` for more
  iron server [--role all] [--project DIR] [--port 4000 | --listen 127.0.0.1:4000] [--tls-cert FILE --tls-key FILE] [--data-dir DIR] [--sim [--set TAG=GENERATOR]...] [--log LEVEL]
      run the site in one process: acquisition, history, alarms, commands, and the dashboard
      on http://127.0.0.1:4000; every request needs a login (make users with `iron user`),
      except under --sim on loopback, where a request without one acts as `local`, admin;
      --listen 0.0.0.0:4000 serves the LAN over HTTPS only: with --tls-cert/--tls-key, else a
      self-signed certificate made once in DIR/tls/, its fingerprint printed at every start;
      --sim reads only the simulator (sim:// sources and each tag's `simulate:`) and sends
      commands to it, --set TAG=GENERATOR simulates one more tag;
      data goes to --data-dir, else $IRON_DATA_DIR, else /var/iron; stop with Ctrl-C;
      with config/notifications.yaml, alarms also go to Telegram (iron dev too): export
      the bot's token as IRON_TELEGRAM_TOKEN first (and IRON_PING_URL for a dead-man's switch);
      the process log goes to stderr, one line per event (journalctl -u iron under systemd):
      --log off|error|warn|info|debug|trace, else $IRON_LOG, else info (warn for iron dev)
  iron user add NAME --role viewer|operator|engineer|admin | passwd NAME | role NAME ROLE | remove NAME | list [--data-dir DIR] [--password-stdin]
      manage who may log in, in auth.db in the data directory (as `iron server` finds it);
      run it on the server's host as the service's user: the first user is
      `iron user add NAME --role admin`; a password is typed twice without echo, or read
      once from standard input with --password-stdin; a running server sees a change
      at its next request
  iron token add NAME | revoke NAME | list [--data-dir DIR]
      manage read tokens for programs, on the server's host; a token reads the site as a viewer
      and can do nothing else; it is printed once, when it is made; `iron site` and
      `iron agent mcp` take it from $IRON_SITE_TOKEN or the file $IRON_SITE_TOKEN_FILE names,
      the address from $IRON_SITE_URL, and a self-signed certificate from $IRON_SITE_CERT
  iron agent mcp [DIR] [--allow-equipment-changes]
      serve the commands from validate to probe, above, as MCP tools over stdio; a change that can
      move equipment is not written but answered as a proposal, unless a person starts
      the server with --allow-equipment-changes
  iron agent skill
      print the conventions the scaffold ships as AGENTS.md
  iron version
  iron help

DIR defaults to the current directory; explain and generate work in the
current directory. Other commands in docs/specs/cli.md are not implemented yet.";

const DEV_HELP: &str = "iron dev — the development loop: the site on the simulator, a live dashboard, hot reload

Usage:
  iron dev [--project DIR] [--port PORT | --listen ADDR:PORT] [--tls-cert FILE --tls-key FILE] [--data-dir DIR] [--set TAG=GENERATOR]... [--log LEVEL]

What it does:
  Runs what `iron server --role all --sim` runs — acquisition, history, alarms, and the
  dashboard on http://127.0.0.1:4000 — with the simulator as the only source: no device
  connection is ever opened. A tag reads its `simulate:` generator (or its sim:// source);
  a tag with neither shows as unknown. A `simulate:` may also be follow, integrate, or calc,
  which read other tags, so a running pump can draw a tank down.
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

fn usage() -> String {
    let ops: String = ops::OPERATIONS.iter().map(|op| format!("  {}\n      {}\n", op.usage(), op.summary)).collect();
    format!("iron — industrial automation as text in Git\n\nUsage:\n{ops}{OTHER_USAGE}")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exit = |result: Result<bool, String>| match result {
        Ok(passed) => ExitCode::from(u8::from(!passed)),
        Err(message) => {
            eprintln!("iron: {}", visible(&message));
            ExitCode::from(2)
        }
    };
    let run = |command: fn(&Args) -> Result<bool, String>, flags: &[&str], valued: &[&str]| {
        exit(Args::parse(&args[1..], flags, valued).and_then(|a| command(&a)))
    };
    match args.first().map(String::as_str) {
        Some("test") if !args.iter().any(|a| ["--sim", "--help", "-h"].contains(&a.as_str())) => {
            exit(Err("only `iron test --sim` is implemented".into()))
        }
        Some(name) if ops::find(name).is_some() => exit(operation(ops::find(name).unwrap_or(&ops::OPERATIONS[0]), &args[1..])),
        Some("new") => run(new, &[], &["--template"]),
        Some("agent") => run(agent, &["--allow-equipment-changes"], &[]),
        Some("token") => run(token, &[], &["--data-dir"]),
        Some("user") => run(user, &["--password-stdin"], &["--role", "--data-dir"]),
        Some("server") => {
            let valued = ["--role", "--project", "--listen", "--port", "--data-dir", "--set", "--log", "--tls-cert", "--tls-key"];
            match Args::parse(&args[1..], &["--sim"], &valued) {
                Ok(a) => server(&a),
                Err(message) => exit(Err(message)),
            }
        }
        Some("dev") if args[1..].iter().any(|a| a == "--help" || a == "-h") => {
            println!("{DEV_HELP}");
            ExitCode::SUCCESS
        }
        Some("dev") => {
            let valued = ["--project", "--listen", "--port", "--data-dir", "--set", "--scenario", "--log", "--tls-cert", "--tls-key"];
            match Args::parse(&args[1..], &["--plant"], &valued) {
                Ok(a) => dev(&a),
                Err(message) => exit(Err(message)),
            }
        }
        Some("version" | "--version" | "-V") => {
            println!("iron {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("help" | "--help" | "-h") => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("iron: {}\n\n{}", other.map_or("no command given".into(), |c| format!("unknown command '{c}'")), usage());
            ExitCode::from(2)
        }
    }
}

fn operation(op: &Operation, argv: &[String]) -> Result<bool, String> {
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", op.help());
        return Ok(true);
    }
    let mut args = Map::new();
    let mut positional = Vec::new();
    let mut json = false;
    let mut argv = argv.iter();
    while let Some(arg) = argv.next() {
        match (arg.as_str(), op.named(arg)) {
            ("--json", _) => json = true,
            (_, Some((name, Kind::Flag))) => drop(args.insert(name.into(), Json::Bool(true))),
            (_, Some((name, Kind::Text | Kind::Edits))) => {
                let value = argv.next().ok_or_else(|| format!("{arg} needs a value"))?;
                args.insert(name.into(), Json::String(value.clone()));
            }
            (a, None) if a.starts_with('-') && a.parse::<f64>().is_err() => {
                return Err(format!("unknown option '{a}'; usage: {}", op.usage()))
            }
            _ => positional.push(arg.clone()),
        }
    }
    let slots: Vec<&str> = op.params.iter().filter(|p| p.cli == Cli::Positional).map(|p| p.name).collect();
    let root = match (slots.is_empty(), positional.len()) {
        (true, 0) => PathBuf::from("."),
        (true, 1) => PathBuf::from(&positional[0]),
        (false, n) if n <= slots.len() => {
            slots.iter().zip(&positional).for_each(|(slot, value)| drop(args.insert((*slot).into(), Json::String(value.clone()))));
            PathBuf::from(".")
        }
        _ => return Err(format!("too many arguments; usage: {}", op.usage())),
    };
    let context = ops::Context::new(ops::Scope::Cli(&root), Some(iron_runtime::probe::probe), EquipmentChanges::Written);
    let mut outcome = ops::run(op, &context, &args)?;
    if outcome.json["status"] == "proposal" && !json {
        let map = outcome.json["map"].as_str().unwrap_or_default().to_string();
        if !std::io::stdin().is_terminal() {
            return Err(format!("no terminal to confirm the columns; pass them explicitly:\n  --map \"{}\"", one_line(&map)));
        }
        let headers: Vec<String> =
            outcome.json["headers"].as_array().into_iter().flatten().filter_map(|h| h.as_str().map(str::to_string)).collect();
        let mapping = confirm(&headers)?;
        args.insert("map".into(), Json::String(io_list::map_arg(&mapping, &headers)));
        outcome = ops::run(op, &context, &args)?;
    }
    let out = if json { format!("{:#}\n", outcome.json) } else { outcome.text };
    let _ = std::io::stdout().write_all(out.as_bytes());
    Ok(outcome.ok)
}

struct Args {
    flags: Vec<String>,
    options: Vec<(String, String)>,
    positional: Vec<String>,
}

impl Args {
    fn parse(args: &[String], known: &[&str], valued: &[&str]) -> Result<Args, String> {
        let mut parsed = Args { flags: Vec::new(), options: Vec::new(), positional: Vec::new() };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if valued.contains(&arg.as_str()) {
                let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
                parsed.options.push((arg.clone(), value.clone()));
            } else if known.contains(&arg.as_str()) {
                parsed.flags.push(arg.clone());
            } else if arg.starts_with('-') {
                return Err(format!("unknown option '{arg}'"));
            } else {
                parsed.positional.push(arg.clone());
            }
        }
        Ok(parsed)
    }

    fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }

    fn option(&self, name: &str) -> Option<String> {
        self.options.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.clone())
    }
}

fn new(args: &Args) -> Result<bool, String> {
    let name = match args.positional.as_slice() {
        [name] => name,
        [kind, _] if kind == "plugin" => return Err("`iron new plugin` is not implemented yet".into()),
        _ => return Err("usage: iron new NAME [--template blank|greenhouse|pump_station|boiler]".into()),
    };
    let template = args.option("--template").map_or(Ok(scaffold::Template::DEFAULT), |t| scaffold::Template::parse(&t))?;
    let files = match scaffold::scaffold(template) {
        Ok(files) => files,
        Err(report) => {
            print!("{}", visible(&report.text()));
            return Err(format!("the '{}' template does not validate; nothing written", template.name()));
        }
    };
    iron_core::project::create(Path::new(name), &files).map_err(|e| e.to_string())?;
    println!("✅ {name}: {} from the '{}' template", plural(files.len(), "file"), template.name());
    println!("next: cd \"{name}\" && iron dev");
    Ok(true)
}

fn agent(args: &Args) -> Result<bool, String> {
    match args.positional.as_slice() {
        [what] if what == "skill" => {
            print!("{}", scaffold::AGENTS_MD);
            Ok(true)
        }
        [what, rest @ ..] if what == "mcp" && rest.len() <= 1 => {
            let root = rest.first().map_or_else(|| PathBuf::from("."), PathBuf::from);
            iron_core::project::load(&root).map_err(|e| e.to_string())?;
            let equipment = if args.has("--allow-equipment-changes") { EquipmentChanges::Written } else { EquipmentChanges::LeftToAPerson };
            iron_core::mcp::Server::new(&root, Some(iron_runtime::probe::probe), equipment)
                .serve(std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        _ => Err("usage: iron agent skill | iron agent mcp [DIR] [--allow-equipment-changes]".into()),
    }
}

fn user(args: &Args) -> Result<bool, String> {
    let change = iron_runtime::users::parse(&args.positional, args.option("--role").as_deref()).map_err(|e| e.to_string())?;
    let data_dir = args.option("--data-dir").map(PathBuf::from);
    let mut store = iron_runtime::users::open(data_dir.as_deref()).map_err(|e| e.to_string())?;
    let stdin = args.has("--password-stdin");
    let done = iron_runtime::users::apply(&mut store, &change, || iron_runtime::users::read_password(stdin)).map_err(|e| e.to_string())?;
    println!("{done}");
    Ok(true)
}

fn token(args: &Args) -> Result<bool, String> {
    let change = iron_runtime::tokens::parse(&args.positional).map_err(|e| e.to_string())?;
    let data_dir = args.option("--data-dir").map(PathBuf::from);
    let mut store = iron_runtime::users::open(data_dir.as_deref()).map_err(|e| e.to_string())?;
    let done = iron_runtime::tokens::apply(&mut store, &change).map_err(|e| e.to_string())?;
    println!("{}", done.answer);
    if let Some(note) = done.note {
        eprintln!("{note}");
    }
    Ok(true)
}

fn start_log(args: &Args, default: process_log::LevelFilter) -> Result<(), String> {
    let level = process_log::level(args.option("--log").as_deref(), default)?;
    process_log::install(level, process_log::Output::Stderr, process_log::secrets_from_env())
}

fn server(args: &Args) -> ExitCode {
    let failed = |message: String, code: u8| {
        process_log::fatal(&message);
        ExitCode::from(code)
    };
    if let Err(message) = start_log(args, process_log::LevelFilter::Info) {
        return failed(message, 2);
    }
    match args.option("--role").as_deref() {
        None | Some("all") => {}
        Some(role @ ("edge" | "server")) => {
            return failed(format!("--role {role} needs the NATS transport binding, which does not exist yet; use --role all"), 2)
        }
        Some(other) => return failed(format!("unknown role '{other}'; roles: all, edge, server"), 2),
    }
    if !args.positional.is_empty() {
        return failed(
            "usage: iron server [--role all] [--project DIR] [--listen ADDR:PORT] [--tls-cert FILE --tls-key FILE] [--data-dir DIR] [--sim [--set TAG=GENERATOR]...]".into(),
            2,
        );
    }
    let mut options = match site_options(args) {
        Ok(options) => options,
        Err(message) => return failed(message, 2),
    };
    options.sim = args.has("--sim");
    let ready = |site: &iron_runtime::Site| {
        started(&Started {
            site: &site.site,
            address: site.address,
            data_dir: &site.data_dir,
            warnings: &site.warnings,
            buffer: &site.buffer,
            notifying: site.notifying.as_deref(),
            fingerprint: site.fingerprint.as_deref(),
        });
    };
    stopped(iron_runtime::run(options, ready))
}

fn site_options(args: &Args) -> Result<iron_runtime::Options, String> {
    let mut options = iron_runtime::Options::new(Path::new(&args.option("--project").unwrap_or_else(|| ".".into())));
    options.edit_files = Some(iron_core::edit::apply_json);
    match (args.option("--listen"), args.option("--port")) {
        (Some(_), Some(_)) => return Err("give --listen or --port, not both".into()),
        (Some(listen), None) => {
            options.listen =
                listen.parse().map_err(|_| format!("--listen {listen}: write an IP address and a port, such as 127.0.0.1:4000"))?;
        }
        (None, Some(port)) => {
            let port: u16 = port.parse().map_err(|_| format!("--port {port}: write a port number, such as 4000"))?;
            options.listen.set_port(port);
        }
        (None, None) => {}
    }
    options.data_dir = args.option("--data-dir").map(PathBuf::from);
    options.tls = match (args.option("--tls-cert"), args.option("--tls-key")) {
        (Some(cert), Some(key)) => Some(iron_runtime::tls::Pair { cert: cert.into(), key: key.into() }),
        (None, None) => None,
        _ => return Err("give --tls-cert and --tls-key together".into()),
    };
    options.sets = args.options.iter().filter(|(name, _)| name == "--set").map(|(_, value)| value.clone()).collect();
    Ok(options)
}

struct Started<'a> {
    site: &'a str,
    address: std::net::SocketAddr,
    data_dir: &'a Path,
    warnings: &'a [String],
    buffer: &'a iron_runtime::BufferStore,
    notifying: Option<&'a str>,
    fingerprint: Option<&'a str>,
}

fn started(s: &Started<'_>) {
    let Started { site, address, data_dir, warnings, buffer, notifying, fingerprint } = *s;
    let scheme = if fingerprint.is_some() { "https" } else { "http" };
    println!("✅ {site} serving {scheme}://{address} — data in {}", data_dir.display());
    if let Some(fingerprint) = fingerprint {
        println!("🔒 certificate SHA-256 {fingerprint}; compare it with the browser's warning the first time");
    }
    if !iron_runtime::has_ui() {
        println!("⚠️  built without the dashboard (ui/dist was missing at compile time); the API is served");
    }
    if let Some(notifying) = notifying {
        println!("📨 {notifying}; the queue is {}", data_dir.join(iron_runtime::NOTIFY_FILE).display());
    }
    for warning in warnings {
        println!("⚠️  {warning}");
    }
    match buffer {
        iron_runtime::BufferStore::Opened => {}
        iron_runtime::BufferStore::Memory => println!("⚠️  the edge buffer is in memory only"),
        iron_runtime::BufferStore::Quarantined(path) => {
            println!("⚠️  the edge buffer store was unreadable and moved to {}; a new one was started", path.display());
        }
        iron_runtime::BufferStore::Unavailable(why) => println!("⚠️  the edge buffer is in memory only: {why}"),
    }
}

fn dev(args: &Args) -> ExitCode {
    let failed = |message: &str| {
        process_log::fatal(message);
        ExitCode::from(2)
    };
    if let Err(message) = start_log(args, process_log::LevelFilter::Warn) {
        return failed(&message);
    }
    if args.option("--scenario").is_some() {
        return failed(iron_runtime::dev::SCENARIO_HINT);
    }
    if args.has("--plant") {
        return failed(iron_runtime::dev::PLANT_HINT);
    }
    if !args.positional.is_empty() {
        return failed("usage: iron dev [--project DIR] [--port PORT | --listen ADDR:PORT] [--data-dir DIR] [--set TAG=GENERATOR]...");
    }
    let options = match site_options(args) {
        Ok(options) => options,
        Err(message) => return failed(&message),
    };
    let ready = |dev: &iron_runtime::dev::Dev| {
        started(&Started {
            site: &dev.site,
            address: dev.address,
            data_dir: &dev.data_dir,
            warnings: &dev.warnings,
            buffer: &dev.buffer,
            notifying: dev.notifying.as_deref(),
            fingerprint: dev.fingerprint.as_deref(),
        });
        println!("watching config/ — save a file to apply it; stop with Ctrl-C");
    };
    let events: iron_runtime::dev::Events = std::sync::Arc::new(|event: &iron_runtime::dev::Event| match event {
        iron_runtime::dev::Event::Applied { generation, took } => {
            println!("↻ applied configuration {generation} in {} ms", took.as_millis());
        }
        iron_runtime::dev::Event::Swapped { generation } => {
            println!("↻ applied configuration {generation} in place: only mimics or dashboards changed, nothing restarted");
        }
        iron_runtime::dev::Event::Restored => println!("✅ the files match the running configuration again"),
        iron_runtime::dev::Event::Unchanged => println!("= saved, but the configuration is unchanged; nothing reloaded"),
        iron_runtime::dev::Event::Rejected(iron_runtime::Rejected::Invalid(report)) => {
            print!("{}", visible(&report.text()));
            println!("❌ not applied — the site keeps running the last valid configuration");
        }
        iron_runtime::dev::Event::Rejected(iron_runtime::Rejected::Refused(message)) => {
            println!("❌ not applied: {}", visible(message));
        }
    });
    stopped(iron_runtime::dev::run(options, ready, events))
}

fn stopped(result: Result<(), iron_runtime::Error>) -> ExitCode {
    match result {
        Ok(()) => {
            process_log::flush();
            println!("stopped cleanly");
            ExitCode::SUCCESS
        }
        Err(e) => {
            process_log::fatal(&e.to_string());
            ExitCode::from(e.exit_code())
        }
    }
}

fn confirm(headers: &[String]) -> Result<io_list::Mapping, String> {
    let mut mapping = io_list::Mapping::new();
    let ask = |question: &str| -> Result<String, String> {
        print!("{question}");
        std::io::stdout().flush().map_err(|e| e.to_string())?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
        Ok(answer.trim().to_string())
    };
    println!("Targets: {}", io_list::Field::targets());
    for (i, header) in headers.iter().enumerate().filter(|(_, h)| !h.is_empty()) {
        let guess = io_list::guess(header).filter(|f| !mapping.values().any(|m| m == f));
        loop {
            let answer = match guess {
                Some(f) => ask(&format!("column '{header}' → {}? [Y/n/other target] ", f.name()))?,
                None => ask(&format!("column '{header}' → [Enter to ignore, or a target] "))?,
            };
            let field = match (answer.as_str(), guess) {
                ("" | "y" | "Y", Some(f)) => Some(f),
                ("" | "n" | "N", _) => None,
                (other, _) => match io_list::Field::parse(other) {
                    Some(f) if !mapping.values().any(|m| *m == f) => Some(f),
                    Some(_) => {
                        println!("  already mapped");
                        continue;
                    }
                    None => {
                        println!("  unknown target; targets: {}", io_list::Field::targets());
                        continue;
                    }
                },
            };
            if let Some(f) = field {
                mapping.insert(i, f);
            }
            break;
        }
    }
    println!("as a flag: --map \"{}\"", io_list::map_arg(&mapping, headers));
    Ok(mapping)
}
