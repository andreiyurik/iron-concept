use crate::explain::{explain, Query};
use crate::io_list::{self, Field};
use crate::probe::{self, Device};
use crate::project;
use iron_config::diag::plural;
use iron_domain::source::Table;
use serde_json::{json, Map, Value as Json};
use std::fmt::Write;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Flag,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Positional,
    Named(&'static str),
}

#[derive(Debug)]
pub struct Param {
    pub name: &'static str,
    pub cli: Cli,
    pub kind: Kind,
    pub required: bool,
    pub choices: &'static [&'static str],
    pub placeholder: &'static str,
    pub description: &'static str,
}

#[derive(Debug)]
pub struct Operation {
    pub name: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub params: &'static [Param],
    pub effects: Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effects {
    pub writes: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub reads_device: bool,
}

impl Effects {
    pub const READS_PROJECT: Effects = Effects { writes: false, destructive: false, idempotent: true, reads_device: false };
    pub const WRITES_PROJECT: Effects = Effects { writes: true, destructive: true, idempotent: false, reads_device: false };
    pub const READS_DEVICE: Effects = Effects { writes: true, destructive: true, idempotent: false, reads_device: true };
}

#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    Cli(&'a Path),
    Project(&'a Path),
}

impl Scope<'_> {
    #[must_use]
    pub fn root(&self) -> &Path {
        match self {
            Scope::Cli(root) | Scope::Project(root) => root,
        }
    }

    fn input(&self, file: &str) -> Result<std::path::PathBuf, String> {
        match self {
            Scope::Cli(root) if *root == Path::new(".") => Ok(file.into()),
            Scope::Cli(root) => Ok(root.join(file)),
            Scope::Project(root) => project::inside(root, file).map_err(|e| e.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub scope: Scope<'a>,
    pub device: Option<Device>,
}

impl<'a> Context<'a> {
    #[must_use]
    pub fn new(scope: Scope<'a>, device: Option<Device>) -> Context<'a> {
        Context { scope, device }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub json: Json,
    pub text: String,
    pub ok: bool,
}

const fn param(name: &'static str, cli: Cli, kind: Kind, placeholder: &'static str, description: &'static str) -> Param {
    Param { name, cli, kind, required: false, choices: &[], placeholder, description }
}

pub const OPERATIONS: [Operation; 4] = [
    Operation {
        name: "validate",
        title: "Validate the project",
        summary: "check every spec against its invariants",
        description: "Check every spec file of the project against IRON's invariants. Returns every diagnostic with a stable code, \
                      the file, the YAML path, a line/column range, what is wrong, and a hint for the fix. Run it after every change.",
        params: &[],
        effects: Effects::READS_PROJECT,
    },
    Operation {
        name: "explain",
        title: "Explain from the derived manifest",
        summary: "give REF (a tag or a command), --area AREA (a context pack), --effective [REF] (YAML with defaults), or --manifest",
        description: "Answer from the plant manifest derived from the spec files. Give exactly one of: `ref` (a tag or command path: \
                      where it comes from, what reads it, who owns it), `area` (a context pack for one area; neighbours appear by name \
                      only), `effective` (tags and commands with defaults applied; `ref` may narrow it to an area, tag, or command), or \
                      `manifest` (the whole manifest).",
        params: &[
            param(
                "ref",
                Cli::Positional,
                Kind::Text,
                "REF",
                "A tag or command path such as zone_1.air_temperature; with `effective`, a scope.",
            ),
            param("area", Cli::Named("--area"), Kind::Text, "AREA", "An area name: return its context pack."),
            param("effective", Cli::Named("--effective"), Kind::Flag, "", "Return the effective tags and commands."),
            param("manifest", Cli::Named("--manifest"), Kind::Flag, "", "Return the whole manifest."),
        ],
        effects: Effects::READS_PROJECT,
    },
    Operation {
        name: "generate",
        title: "Generate tag specs from an IO list",
        summary: "import an IO list (.xlsx, .xls, .ods) into config/tags/; columns are confirmed interactively unless --map is given",
        description: "Import an IO list (.xlsx, .xls, .ods) into config/tags/ through IRON's edit operations. Without `map` nothing \
                      is written: the answer is the proposed mapping of the sheet's columns, to be confirmed and passed back as `map`. \
                      Existing tags are never changed; every row that is not imported is reported with its reason.",
        params: &[
            Param {
                name: "what",
                cli: Cli::Positional,
                kind: Kind::Text,
                required: true,
                choices: &["from-io-list"],
                placeholder: "WHAT",
                description: "What to generate. Only from-io-list exists.",
            },
            Param {
                name: "file",
                cli: Cli::Positional,
                kind: Kind::Text,
                required: true,
                choices: &[],
                placeholder: "FILE",
                description: "The IO list, relative to the project directory.",
            },
            param("map", Cli::Named("--map"), Kind::Text, "MAP", "Columns to targets, such as \"Tag No=name, Address=source\"."),
            param("area", Cli::Named("--area"), Kind::Text, "AREA", "The area for rows whose tag name has none."),
            param("connection", Cli::Named("--connection"), Kind::Text, "HOST", "The host for addresses that name none."),
            param("sheet", Cli::Named("--sheet"), Kind::Text, "NAME", "The sheet to read; the first one by default."),
        ],
        effects: Effects::WRITES_PROJECT,
    },
    Operation {
        name: "probe",
        title: "Probe an unknown Modbus TCP device",
        summary: "read a live device, read function codes only: which addresses answer (default holding 0-15), and with --at or \
                  --expect TAG=VALUE, which byte order gives the value its display shows; --write corrects a configured tag's order",
        description: "Read a Modbus TCP device with read function codes 1-4 only, inside fixed caps (64 requests, 256 addresses per \
                      range, 100 ms apart). `host` is HOST, HOST:PORT, or a connection name from config/connections.yaml. Ranges \
                      report each address's value or Modbus exception. `at` reads one register pair and decodes it as float32 and \
                      int32 under every byte order; `expect` (VALUE, or TAG=VALUE for a configured tag's address, type, and scaling) \
                      ranks them and gives a ready source/type snippet. `write` with TAG=VALUE sets the best order on the tag's \
                      source through the edit operations. This is traffic on a plant network: use it only where reading is allowed.",
        params: &[
            Param {
                name: "host",
                cli: Cli::Positional,
                kind: Kind::Text,
                required: true,
                choices: &[],
                placeholder: "HOST[:PORT]",
                description: "The device: HOST, HOST:PORT, or a connection name from config/connections.yaml.",
            },
            param("unit_id", Cli::Named("--unit-id"), Kind::Text, "N", "The Modbus unit identifier (default 1, or the connection's)."),
            param("holding", Cli::Named("--holding"), Kind::Text, "A-B", "Holding registers to scan, such as 0-63."),
            param("input", Cli::Named("--input"), Kind::Text, "A-B", "Input registers to scan."),
            param("coil", Cli::Named("--coil"), Kind::Text, "A-B", "Coils to scan."),
            param("discrete", Cli::Named("--discrete"), Kind::Text, "A-B", "Discrete inputs to scan."),
            param("at", Cli::Named("--at"), Kind::Text, "TABLE/ADDRESS", "A register pair to decode, such as holding/4."),
            param(
                "expect",
                Cli::Named("--expect"),
                Kind::Text,
                "[TAG=]VALUE",
                "The value the device's display shows; TAG=VALUE probes that configured tag's address.",
            ),
            param("interval", Cli::Named("--interval"), Kind::Text, "MS", "Milliseconds between requests; never below 100."),
            param("write", Cli::Named("--write"), Kind::Flag, "", "With --expect TAG=VALUE: set the best order on the tag's source."),
        ],
        effects: Effects::READS_DEVICE,
    },
];

#[must_use]
pub fn find(name: &str) -> Option<&'static Operation> {
    OPERATIONS.iter().find(|o| o.name == name)
}

impl Operation {
    #[must_use]
    pub fn input_schema(&self) -> Json {
        let properties: Map<String, Json> = self
            .params
            .iter()
            .map(|p| {
                let mut schema = json!({ "description": p.description });
                schema["type"] = json!(if p.kind == Kind::Flag { "boolean" } else { "string" });
                if !p.choices.is_empty() {
                    schema["enum"] = json!(p.choices);
                }
                (p.name.to_string(), schema)
            })
            .collect();
        let required: Vec<&str> = self.params.iter().filter(|p| p.required).map(|p| p.name).collect();
        json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
    }

    #[must_use]
    pub fn usage(&self) -> String {
        let mut out = format!("iron {}", self.name);
        if !self.params.iter().any(|p| p.cli == Cli::Positional) {
            out.push_str(" [DIR]");
        }
        for p in self.params {
            let shown = match (p.cli, p.kind) {
                (Cli::Positional, _) if p.choices.len() == 1 => p.choices[0].to_string(),
                (Cli::Positional, _) => p.placeholder.to_string(),
                (Cli::Named(flag), Kind::Flag) => flag.to_string(),
                (Cli::Named(flag), Kind::Text) => format!("{flag} {}", p.placeholder),
            };
            let _ = if p.required { write!(out, " {shown}") } else { write!(out, " [{shown}]") };
        }
        out.push_str(" [--json]");
        out
    }

    #[must_use]
    pub fn help(&self) -> String {
        let mut out = format!("{} — {}\n\nUsage:\n  {}\n\n{}\n\nArguments:\n", self.name, self.title, self.usage(), self.description);
        for p in self.params {
            let shown = match (p.cli, p.kind) {
                (Cli::Positional, _) => p.placeholder.to_string(),
                (Cli::Named(flag), Kind::Flag) => flag.to_string(),
                (Cli::Named(flag), Kind::Text) => format!("{flag} {}", p.placeholder),
            };
            let _ = writeln!(out, "  {shown:<24} {}", p.description);
        }
        let _ = writeln!(out, "  {:<24} print the answer as JSON (the document the MCP tool returns)", "--json");
        out
    }

    fn check(&self, args: &Map<String, Json>) -> Result<(), String> {
        for (key, value) in args {
            let p = self.params.iter().find(|p| p.name == key).ok_or_else(|| {
                let known: Vec<&str> = self.params.iter().map(|p| p.name).collect();
                format!(
                    "{}: unknown argument '{key}'; arguments: {}",
                    self.name,
                    if known.is_empty() { "none".into() } else { known.join(", ") }
                )
            })?;
            match (p.kind, value) {
                (Kind::Flag, Json::Bool(_)) => {}
                (Kind::Text, Json::String(s)) if p.choices.is_empty() || p.choices.contains(&s.as_str()) => {}
                (Kind::Text, Json::String(s)) => return Err(format!("{}: '{s}' is not one of {}", p.name, p.choices.join(", "))),
                (Kind::Flag, _) => return Err(format!("{}: expected true or false", p.name)),
                (Kind::Text, _) => return Err(format!("{}: expected text", p.name)),
            }
        }
        match self.params.iter().find(|p| p.required && !args.contains_key(p.name)) {
            Some(p) => Err(format!("{}: missing '{}'; usage: {}", self.name, p.name, self.usage())),
            None => Ok(()),
        }
    }
}

pub fn run(op: &Operation, context: &Context, args: &Map<String, Json>) -> Result<Outcome, String> {
    let scope = context.scope;
    let root = scope.root();
    op.check(args)?;
    let text = |k: &str| args.get(k).and_then(Json::as_str).map(str::to_string);
    let flag = |k: &str| args.get(k).and_then(Json::as_bool).unwrap_or(false);
    let files = || project::load(root).map_err(|e| e.to_string());
    match op.name {
        "validate" => {
            let report = iron_config::validate(&files()?);
            Ok(Outcome { json: report.to_json(), text: report.text(), ok: report.is_valid() })
        }
        "explain" => {
            let query = match (text("ref"), text("area"), flag("effective"), flag("manifest")) {
                (scope, None, true, false) => Query::Effective(scope),
                (None, None, false, true) => Query::Manifest,
                (None, Some(area), false, false) => Query::Area(area),
                (Some(r), None, false, false) => Query::Ref(r),
                _ => return Err(format!("explain: give exactly one of ref, area, effective, manifest; usage: {}", op.usage())),
            };
            Ok(match explain(&files()?, &query) {
                Ok(answer) => Outcome { json: answer.json, text: answer.text, ok: answer.found },
                Err(report) => Outcome {
                    json: report.to_json(),
                    text: format!("{}nothing explained: the project is invalid\n", report.text()),
                    ok: false,
                },
            })
        }
        "generate" => generate(
            scope,
            &files()?,
            text("file").unwrap_or_default(),
            text("map"),
            text("sheet"),
            io_list::Options { area: text("area"), connection: text("connection") },
        ),
        "probe" => {
            let device = context.device.ok_or("probe: this build has no device access; run `iron probe` from the iron binary")?;
            let tables = [("holding", Table::Holding), ("input", Table::Input), ("coil", Table::Coil), ("discrete", Table::Discrete)];
            let args = probe::Args {
                host: text("host").unwrap_or_default(),
                unit_id: text("unit_id"),
                ranges: tables.iter().filter_map(|(name, table)| Some((*table, text(name)?))).collect(),
                at: text("at"),
                expect: text("expect"),
                interval: text("interval"),
                write: flag("write"),
            };
            let done = probe::run(files(), &args, device)?;
            project::write(root, &done.changed).map_err(|e| e.to_string())?;
            Ok(done.outcome)
        }
        other => Err(format!("unknown operation '{other}'")),
    }
}

fn generate(
    scope: Scope,
    files: &iron_config::Files,
    file: String,
    map: Option<String>,
    sheet: Option<String>,
    options: io_list::Options,
) -> Result<Outcome, String> {
    let root = scope.root();
    let sheet = io_list::read(&scope.input(&file)?, sheet.as_deref())?;
    let Some(map) = map else {
        let guess = io_list::guess_all(&sheet.headers);
        let arg = io_list::map_arg(&guess, &sheet.headers);
        let mapping: Vec<Json> =
            guess.iter().map(|(i, f)| json!({ "column": i + 1, "header": sheet.headers[*i], "target": f.name() })).collect();
        let targets: Vec<&str> = Field::targets_list().collect();
        let json = json!({
            "status": "proposal",
            "file": file,
            "sheet": sheet.name,
            "headers": sheet.headers,
            "mapping": mapping,
            "map": arg,
            "targets": targets,
            "written": [],
        });
        let mut text = String::from("Proposed columns (nothing written):\n");
        for (i, f) in &guess {
            let _ = writeln!(text, "  {} → {}", sheet.headers[*i], f.name());
        }
        let _ = writeln!(text, "To import, confirm and pass:\n  --map \"{arg}\"");
        return Ok(Outcome { json, text, ok: true });
    };
    let mapping = io_list::parse_map(&map, &sheet.headers)?;
    let document = io_list::document_name(root, &file);
    let done = match io_list::import(files, &document, &sheet, &mapping, &options) {
        Ok(done) => done,
        Err(report) => {
            return Ok(Outcome { json: report.to_json(), text: format!("{}nothing imported\n", report.text()), ok: false });
        }
    };
    let mut written = done.changed.clone();
    written.insert("import-report.md".into(), done.report(&document, &sheet.name));
    project::write(root, &written).map_err(|e| e.to_string())?;
    let json = json!({
        "status": "ok",
        "tags": done.tags,
        "skipped": done.skipped.iter().map(|(row, reason)| json!({ "row": row, "reason": reason })).collect::<Vec<_>>(),
        "conversions": done.conversions.iter().map(|(row, address, source)| json!({ "row": row, "address": address, "source": source })).collect::<Vec<_>>(),
        "assumptions": done.assumptions.iter().map(|(row, tag, assumed)| json!({ "row": row, "tag": tag, "assumed": assumed })).collect::<Vec<_>>(),
        "written": written.keys().collect::<Vec<_>>(),
    });
    let mut text = format!("✅ {} generated\n", plural(done.tags.len(), "tag"));
    if !done.skipped.is_empty() {
        let _ = writeln!(text, "⚠️  {} skipped (listed in import-report.md)", plural(done.skipped.len(), "row"));
    }
    if !done.assumptions.is_empty() {
        let _ = writeln!(text, "⚠️  {} assumed — check them (listed in import-report.md)", plural(done.assumptions.len(), "type"));
    }
    Ok(Outcome { json, text, ok: true })
}
