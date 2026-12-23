#![warn(clippy::print_stdout, clippy::print_stderr)]

mod console;
mod help;

use console::{complain, say, show};
use iron_config::diag::plural;
use iron_config::visible::{one_line, visible};
use iron_core::git::{self, NewRepository};
use iron_core::ops::{self, Answer, Cli, EquipmentChanges, Kind, Operation};
use iron_core::{io_list, scaffold};
use iron_runtime::process_log;
use serde_json::{Map, Value as Json};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let finished = command();
    match console::cut_short() {
        Some(reason) => {
            complain(format_args!("iron: the output is incomplete: {reason}"));
            ExitCode::from(2)
        }
        None => finished,
    }
}

fn command() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exit = |result: Result<bool, String>| match result {
        Ok(passed) => ExitCode::from(u8::from(!passed)),
        Err(message) => {
            complain(format_args!("iron: {}", visible(&message)));
            ExitCode::from(2)
        }
    };
    let run = |command: fn(&Args) -> Result<bool, String>, flags: &[&str], valued: &[&str]| {
        exit(Args::parse(&args[1..], flags, valued).and_then(|a| command(&a)))
    };
    let asks_help = args.iter().skip(1).any(|a| a == "--help" || a == "-h");
    if let Some(text) = args.first().filter(|_| asks_help).and_then(|name| help::of(name)) {
        show(text);
        return ExitCode::SUCCESS;
    }
    match args.first().map(String::as_str) {
        Some("test") if !args.iter().any(|a| a == "--sim") => exit(Err("only `iron test --sim` is implemented".into())),
        Some(name) if ops::find(name).is_some() => exit(operation(ops::find(name).unwrap_or(&ops::OPERATIONS[0]), &args[1..])),
        Some("new") => run(new, &[], &["--template"]),
        Some("agent") => run(agent, &[], &[]),
        Some("token") => run(token, &[], &["--data-dir"]),
        Some("user") => run(user, &["--password-stdin"], &["--role", "--data-dir"]),
        Some("backup") => run(backup, &["--overwrite"], &["--data-dir"]),
        Some("restore") => run(restore, &[], &["--data-dir", "--project"]),
        Some("server") => {
            let valued = ["--role", "--project", "--listen", "--port", "--data-dir", "--set", "--log", "--tls-cert", "--tls-key"];
            match Args::parse(&args[1..], &["--sim"], &valued) {
                Ok(a) => server(&a),
                Err(message) => exit(Err(message)),
            }
        }
        Some("dev") => {
            let valued = ["--project", "--listen", "--port", "--data-dir", "--set", "--scenario", "--log", "--tls-cert", "--tls-key"];
            match Args::parse(&args[1..], &["--plant"], &valued) {
                Ok(a) => dev(&a),
                Err(message) => exit(Err(message)),
            }
        }
        Some("version" | "--version" | "-V") => {
            say!("iron {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("help" | "--help" | "-h") => match args.get(1).map(|name| (name, help::of(name))) {
            None => {
                show(help::overview());
                ExitCode::SUCCESS
            }
            Some((_, Some(text))) => {
                show(text);
                ExitCode::SUCCESS
            }
            Some((name, None)) => exit(Err(unknown(name))),
        },
        Some(name) => exit(Err(unknown(name))),
        None => {
            complain(format_args!("iron: no command given\n\n{}", help::overview().trim_end()));
            ExitCode::from(2)
        }
    }
}

fn unknown(name: &str) -> String {
    format!("unknown command '{name}'; iron help lists the commands")
}

fn operation(op: &Operation, argv: &[String]) -> Result<bool, String> {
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
    let context =
        ops::Context::new(ops::Scope::Cli(&root), Some(iron_runtime::probe::probe), EquipmentChanges::AcceptedBy(at_the_terminal));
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
    show(out);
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
        _ => return Err("usage: iron new NAME [--template blank|greenhouse|pump_station|boiler]".into()),
    };
    let template = args.option("--template").map_or(Ok(scaffold::Template::DEFAULT), |t| scaffold::Template::parse(&t))?;
    let files = match scaffold::scaffold(template) {
        Ok(files) => files,
        Err(report) => {
            show(visible(&report.text()));
            return Err(format!("the '{}' template does not validate; nothing written", template.name()));
        }
    };
    iron_core::project::create(Path::new(name), &files).map_err(|e| e.to_string())?;
    say!("✅ {name}: {} from the '{}' template", plural(files.len(), "file"), template.name());
    match git::start(Path::new(name)) {
        NewRepository::Started => say!("✅ a Git repository was started in it; nothing is committed yet"),
        NewRepository::AlreadyInside => say!("   it is inside an existing Git repository"),
        NewRepository::NotStarted(why) => {
            say!("⚠️  no Git repository: {why}. `iron review` and the history of changes need one: run git init in {name}");
        }
    }
    say!("next: cd \"{name}\" && iron dev");
    Ok(true)
}

fn agent(args: &Args) -> Result<bool, String> {
    match args.positional.as_slice() {
        [what] if what == "skill" => {
            show(scaffold::AGENTS_MD);
            Ok(true)
        }
        [what, rest @ ..] if what == "mcp" && rest.len() <= 1 => {
            let root = rest.first().map_or_else(|| PathBuf::from("."), PathBuf::from);
            iron_core::project::load(&root).map_err(|e| e.to_string())?;
            iron_core::mcp::Server::new(&root, Some(iron_runtime::probe::probe))
                .serve(std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        _ => Err("usage: iron agent skill | iron agent mcp [DIR]".into()),
    }
}

fn user(args: &Args) -> Result<bool, String> {
    let change = iron_runtime::users::parse(&args.positional, args.option("--role").as_deref()).map_err(|e| e.to_string())?;
    let data_dir = args.option("--data-dir").map(PathBuf::from);
    let mut store = iron_runtime::users::open(data_dir.as_deref()).map_err(|e| e.to_string())?;
    let stdin = args.has("--password-stdin");
    let done = iron_runtime::users::apply(&mut store, &change, || iron_runtime::users::read_password(stdin)).map_err(|e| e.to_string())?;
    say!("{done}");
    Ok(true)
}

fn token(args: &Args) -> Result<bool, String> {
    let change = iron_runtime::tokens::parse(&args.positional).map_err(|e| e.to_string())?;
    let data_dir = args.option("--data-dir").map(PathBuf::from);
    let mut store = iron_runtime::users::open(data_dir.as_deref()).map_err(|e| e.to_string())?;
    let done = iron_runtime::tokens::apply(&mut store, &change).map_err(|e| e.to_string())?;
    say!("{}", done.answer);
    if let Some(note) = done.note {
        complain(note);
    }
    Ok(true)
}

#[cfg(unix)]
fn backup(args: &Args) -> Result<bool, String> {
    let [file] = args.positional.as_slice() else {
        return Err("usage: iron backup FILE [--data-dir DIR] [--overwrite]".into());
    };
    let data_dir = args.option("--data-dir").map(PathBuf::from);
    let saved =
        iron_runtime::backup::save(Path::new(file), data_dir.as_deref(), args.has("--overwrite"), &mut |progress| say!("{progress}"))
            .map_err(|e| e.to_string())?;
    say!("{saved}");
    Ok(true)
}

#[cfg(unix)]
fn restore(args: &Args) -> Result<bool, String> {
    let [file] = args.positional.as_slice() else {
        return Err("usage: iron restore FILE [--data-dir DIR] [--project DIR]".into());
    };
    let (data_dir, project) = (args.option("--data-dir").map(PathBuf::from), args.option("--project").map(PathBuf::from));
    let restored =
        iron_runtime::backup::restore(Path::new(file), data_dir.as_deref(), project.as_deref(), &mut |progress| say!("{progress}"))
            .map_err(|e| e.to_string())?;
    say!("{restored}");
    Ok(true)
}

#[cfg(not(unix))]
fn backup(_: &Args) -> Result<bool, String> {
    Err("iron backup runs on Linux only".into())
}

#[cfg(not(unix))]
fn restore(_: &Args) -> Result<bool, String> {
    Err("iron restore runs on Linux only".into())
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
    say!("✅ {site} serving {scheme}://{address} — data in {}", data_dir.display());
    if let Some(fingerprint) = fingerprint {
        say!("🔒 certificate SHA-256 {fingerprint}; compare it with the browser's warning the first time");
    }
    if !iron_runtime::has_ui() {
        say!("⚠️  built without the dashboard (ui/dist was missing at compile time); the API is served");
    }
    if let Some(notifying) = notifying {
        say!("📨 {notifying}; the queue is {}", data_dir.join(iron_runtime::NOTIFY_FILE).display());
    }
    for warning in warnings {
        say!("⚠️  {warning}");
    }
    match buffer {
        iron_runtime::BufferStore::Opened => {}
        iron_runtime::BufferStore::Memory => say!("⚠️  the edge buffer is in memory only"),
        iron_runtime::BufferStore::Quarantined(path) => {
            say!("⚠️  the edge buffer store was unreadable and moved to {}; a new one was started", path.display());
        }
        iron_runtime::BufferStore::Unavailable(why) => say!("⚠️  the edge buffer is in memory only: {why}"),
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
        say!("watching config/ — save a file to apply it; stop with Ctrl-C");
    };
    let events: iron_runtime::dev::Events = std::sync::Arc::new(|event: &iron_runtime::dev::Event| match event {
        iron_runtime::dev::Event::Applied { generation, took } => {
            say!("↻ applied configuration {generation} in {} ms", took.as_millis());
        }
        iron_runtime::dev::Event::Swapped { generation } => {
            say!("↻ applied configuration {generation} in place: only mimics or dashboards changed, nothing restarted");
        }
        iron_runtime::dev::Event::Restored => say!("✅ the files match the running configuration again"),
        iron_runtime::dev::Event::Unchanged => say!("= saved, but the configuration is unchanged; nothing reloaded"),
        iron_runtime::dev::Event::Rejected(iron_runtime::Rejected::Invalid(report)) => {
            show(visible(&report.text()));
            say!("❌ not applied — the site keeps running the last valid configuration");
        }
        iron_runtime::dev::Event::Rejected(iron_runtime::Rejected::Refused(message)) => {
            say!("❌ not applied: {}", visible(message));
        }
    });
    stopped(iron_runtime::dev::run(options, ready, events))
}

fn stopped(result: Result<(), iron_runtime::Error>) -> ExitCode {
    match result {
        Ok(()) => {
            process_log::flush();
            say!("stopped cleanly");
            ExitCode::SUCCESS
        }
        Err(e) => {
            process_log::fatal(&e.to_string());
            ExitCode::from(e.exit_code())
        }
    }
}

fn at_the_terminal(shown: &str) -> Answer {
    let Ok(mut terminal) = std::fs::OpenOptions::new().read(true).write(true).open("/dev/tty") else {
        return Answer::NobodyToAsk;
    };
    let number = (1000 + RandomState::new().build_hasher().finish() % 9000).to_string();
    if write!(terminal, "{shown}Type {number} to write this change, anything else to leave it: ").is_err() {
        return Answer::NobodyToAsk;
    }
    let mut answer = String::new();
    match std::io::BufReader::new(terminal).read_line(&mut answer) {
        Ok(_) if answer.ends_with('\n') && answer.trim() == number => Answer::Accepted,
        _ => Answer::Declined,
    }
}

fn confirm(headers: &[String]) -> Result<io_list::Mapping, String> {
    let mut mapping = io_list::Mapping::new();
    let ask = |question: &str| -> Result<String, String> {
        show(question);
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
        Ok(answer.trim().to_string())
    };
    say!("Targets: {}", io_list::Field::targets());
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
                        say!("  already mapped");
                        continue;
                    }
                    None => {
                        say!("  unknown target; targets: {}", io_list::Field::targets());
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
    say!("as a flag: --map \"{}\"", io_list::map_arg(&mapping, headers));
    Ok(mapping)
}
