use iron_core::{io_list, scaffold, Report, Severity};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
iron — industrial automation as text in Git

Usage:
  iron new NAME [--template blank|greenhouse]
                                 scaffold a project in a new directory NAME
  iron validate [DIR] [--json]   check every spec against its invariants
  iron test --sim [DIR] [--json] run every simulation scenario
  iron generate from-io-list FILE [--map MAP] [--area AREA] [--connection HOST] [--sheet NAME]
                                 import an IO list (.xlsx, .xls, .ods) into config/tags/
                                 in the current project; columns are confirmed
                                 interactively unless --map is given
  iron explain REF [--json]      a tag or a command: where it comes from, what reads it, who owns it
  iron explain --area AREA [--json]
                                 a context pack for one area, Markdown by default
  iron explain --effective [SCOPE] [--json]
                                 tags and commands with defaults applied, as YAML
  iron explain --manifest        the derived plant manifest, as JSON
  iron agent skill               print the conventions the scaffold ships as AGENTS.md
  iron version                   print the version
  iron help                      print this text

DIR defaults to the current directory; explain and generate work in the
current directory. Other commands in docs/specs/cli.md
are not implemented yet.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let run = |command: fn(&Args) -> Result<bool, String>, flags: &[&str], valued: &[&str]| match Args::parse(&args[1..], flags, valued)
        .and_then(|a| command(&a))
    {
        Ok(passed) => ExitCode::from(u8::from(!passed)),
        Err(message) => {
            eprintln!("iron: {message}");
            ExitCode::from(2)
        }
    };
    match args.first().map(String::as_str) {
        Some("new") => run(new, &[], &["--template"]),
        Some("agent") => run(agent, &[], &[]),
        Some("explain") => run(explain, &["--json", "--effective", "--manifest"], &["--area"]),
        Some("validate") => run(validate, &["--json"], &[]),
        Some("test") => run(test, &["--json", "--sim"], &[]),
        Some("generate") => run(generate, &[], &["--map", "--area", "--connection", "--sheet"]),
        Some("version" | "--version" | "-V") => {
            println!("iron {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("iron: {}\n\n{USAGE}", other.map_or("no command given".into(), |c| format!("unknown command '{c}'")));
            ExitCode::from(2)
        }
    }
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

    fn dir(&self) -> Result<PathBuf, String> {
        match self.positional.as_slice() {
            [] => Ok(".".into()),
            [dir] => Ok(dir.into()),
            _ => Err("expected at most one directory".into()),
        }
    }

    fn files(&self) -> Result<iron_core::Files, String> {
        iron_core::project::load(&self.dir()?).map_err(|e| e.to_string())
    }
}

fn new(args: &Args) -> Result<bool, String> {
    let name = match args.positional.as_slice() {
        [name] => name,
        [kind, _] if kind == "plugin" => return Err("`iron new plugin` is not implemented yet".into()),
        _ => return Err("usage: iron new NAME [--template blank|greenhouse]".into()),
    };
    let template = args.option("--template").map_or(Ok(scaffold::Template::DEFAULT), |t| scaffold::Template::parse(&t))?;
    let files = match scaffold::scaffold(template) {
        Ok(files) => files,
        Err(report) => {
            print_report(&report, false);
            return Err(format!("the '{}' template does not validate; nothing written", template.name()));
        }
    };
    iron_core::project::create(Path::new(name), &files).map_err(|e| e.to_string())?;
    println!("✅ {name}: {} from the '{}' template", plural(files.len(), "file"), template.name());
    println!("next: cd \"{name}\" && iron validate");
    Ok(true)
}

fn explain(args: &Args) -> Result<bool, String> {
    use iron_core::explain::Query;
    let usage = "usage: iron explain REF | --area AREA | --effective [SCOPE] | --manifest  [--json]";
    let one = match args.positional.as_slice() {
        [] => None,
        [r] => Some(r.clone()),
        _ => return Err(usage.into()),
    };
    let query = match (one, args.option("--area"), args.has("--effective"), args.has("--manifest")) {
        (scope, None, true, false) => Query::Effective(scope),
        (None, None, false, true) => Query::Manifest,
        (None, Some(area), false, false) => Query::Area(area),
        (Some(r), None, false, false) => Query::Ref(r),
        _ => return Err(usage.into()),
    };
    let json = args.has("--json");
    let files = iron_core::project::load(Path::new(".")).map_err(|e| e.to_string())?;
    match iron_core::explain::explain(&files, &query) {
        Ok(answer) if json => {
            println!("{:#}", answer.json);
            Ok(answer.found)
        }
        Ok(answer) => {
            print!("{}", answer.text);
            Ok(answer.found)
        }
        Err(report) => {
            print_report(&report, json);
            if !json {
                println!("nothing explained: the project is invalid");
            }
            Ok(false)
        }
    }
}

fn agent(args: &Args) -> Result<bool, String> {
    match args.positional.as_slice() {
        [what] if what == "skill" => {
            print!("{}", scaffold::AGENTS_MD);
            Ok(true)
        }
        _ => Err("usage: iron agent skill".into()),
    }
}

fn validate(args: &Args) -> Result<bool, String> {
    let report = iron_core::validate(&args.files()?);
    print_report(&report, args.has("--json"));
    Ok(report.is_valid())
}

fn test(args: &Args) -> Result<bool, String> {
    if !args.has("--sim") {
        return Err("only `iron test --sim` is implemented".into());
    }
    let json = args.has("--json");
    let outcomes = match iron_core::sim::test(&args.files()?) {
        Ok(outcomes) => outcomes,
        Err(report) => {
            print_report(&report, json);
            if !json {
                println!("scenarios not run: the project is invalid");
            }
            return Ok(false);
        }
    };
    let failed = outcomes.iter().filter(|o| !o.passed).count();
    if json {
        let status = if failed == 0 { "ok" } else { "failed" };
        println!("{:#}", serde_json::json!({ "status": status, "scenarios": outcomes }));
        return Ok(failed == 0);
    }
    for o in &outcomes {
        println!("{} {}", if o.passed { "✅" } else { "❌" }, o.name);
        o.failures.iter().for_each(|f| println!("   {f}"));
    }
    match (outcomes.len(), failed) {
        (0, _) => println!("no scenarios in test/sim/scenarios/"),
        (n, 0) => println!("{n} passed"),
        (n, f) => println!("{} passed, {f} failed", n - f),
    }
    Ok(failed == 0)
}

fn generate(args: &Args) -> Result<bool, String> {
    let [what, file] = args.positional.as_slice() else {
        return Err("usage: iron generate from-io-list FILE [--map MAP] [--area AREA] [--connection HOST] [--sheet NAME]".to_string());
    };
    if what != "from-io-list" {
        return Err(format!("only `iron generate from-io-list` is implemented, not '{what}'"));
    }
    let root = PathBuf::from(".");
    let files = iron_core::project::load(&root).map_err(|e| e.to_string())?;
    let sheet = io_list::read(Path::new(file), args.option("--sheet").as_deref())?;
    let mapping = match args.option("--map") {
        Some(map) => io_list::parse_map(&map, &sheet.headers)?,
        None if std::io::stdin().is_terminal() => confirm(&sheet.headers)?,
        None => {
            let guess = io_list::map_arg(&io_list::guess_all(&sheet.headers), &sheet.headers);
            return Err(format!("no terminal to confirm the columns; pass them explicitly:\n  --map \"{guess}\""));
        }
    };
    let options = io_list::Options { area: args.option("--area"), connection: args.option("--connection") };
    let done = match io_list::import(&files, &sheet, &mapping, &options) {
        Ok(done) => done,
        Err(report) => {
            print_report(&report, false);
            println!("nothing imported");
            return Ok(false);
        }
    };
    let write = |path: &Path, text: &str| -> Result<(), String> {
        path.parent()
            .map(std::fs::create_dir_all)
            .transpose()
            .and_then(|_| std::fs::write(path, text))
            .map_err(|e| format!("{}: {e}", path.display()))
    };
    for (path, text) in &done.changed {
        write(&root.join(path), text)?;
    }
    write(&root.join("import-report.md"), &done.report(file, &sheet.name))?;
    println!("✅ {} generated", plural(done.tags.len(), "tag"));
    if !done.skipped.is_empty() {
        println!("⚠️  {} skipped (listed in import-report.md)", plural(done.skipped.len(), "row"));
    }
    if !done.assumptions.is_empty() {
        println!("⚠️  {} assumed — check them (listed in import-report.md)", plural(done.assumptions.len(), "type"));
    }
    Ok(true)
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

fn print_report(report: &Report, json: bool) {
    if json {
        let mut doc = serde_json::to_value(report).unwrap_or_default();
        doc["status"] = if report.is_valid() { "ok" } else { "invalid" }.into();
        println!("{doc:#}");
        return;
    }
    for d in &report.diagnostics {
        let mark = if d.severity == Severity::Error { "❌" } else { "⚠️ " };
        let l = &d.location;
        let subject = if l.path.is_empty() { String::new() } else { format!("  {}", l.path) };
        println!("{mark} {}:{}:{}{subject}", l.file, l.line, l.col);
        let rule = d.requirement.map_or_else(|| d.code.to_string(), |r| format!("{} · {r}", d.code));
        println!("   {}  [{rule}]\n   hint: {}", d.message, d.hint);
    }
    let errors = report.errors();
    let warnings = report.diagnostics.len() - errors;
    let counts = format!("{}, {}", plural(report.tags, "tag"), plural(report.commands, "command"));
    match (errors, warnings) {
        (0, 0) => println!("✅ {counts} — valid"),
        (0, w) => println!("✅ {counts} — valid, {}", plural(w, "warning")),
        (e, w) => println!("{counts} — {}, {}", plural(e, "error"), plural(w, "warning")),
    }
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
