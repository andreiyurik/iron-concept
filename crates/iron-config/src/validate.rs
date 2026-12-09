use crate::diag::{self, Diagnostic, Location, Report, Rule};
use crate::files::Files;
use crate::model::{
    AlarmInfo, Command, Connection, Declaration, Field, Liveness, Misplaced, Notifications, Position, Project, Recipient, Setting, Source,
    Step, Tag, BOOL_DEADBAND, COMMAND_TTL, DEFAULT_ADJUSTABLE, DEFAULT_ALARM_DEADBAND, DEFAULT_DEADBAND, DEFAULT_FEEDBACK_TIMEOUT,
    DEFAULT_OFF_DELAY, DEFAULT_ON_DELAY, DEFAULT_REQUIRES_CONFIRM, DEFAULT_REQUIRES_ROLE, DEFAULT_SCAN_RATE, EVIDENCE, EVIDENCE_DOCUMENT,
    EVIDENCE_KEYS, EVIDENCE_QUOTE, MAX_PORT, NOTIFICATIONS_FILE, POLICY_NAMES, QUOTE_MAX_CHARS,
};
use crate::yaml::{self, Entry, Member, Node, Span, Value};
use iron_domain::alarm::{AlarmDef, Condition, NamedAlarm, LEVELS};
use iron_domain::alarm_state::Role;
use iron_domain::command::{hold_value, CommandDef};
use iron_domain::decode::ByteOrder;
use iron_domain::expr::{self, ErrorKind, Expr, Type};
use iron_domain::history::{Keep, Retention};
use iron_domain::path::{is_path_segment, Alias, CommandPath, TagPath};
use iron_domain::poll::MAX_REGISTERS;
use iron_domain::scaling::Scaling;
use iron_domain::sim::{parse_sim, Generator, GRAMMAR as SIM_GRAMMAR};
use iron_domain::source::{parse_modbus, SourceError, Table};
use iron_domain::time::Millis;
use iron_domain::{TagType, Value as DomainValue};
use std::collections::{BTreeMap, BTreeSet};

const SCHEMES: [&str; 10] = ["modbus", "modbus+rtu", "opcua", "s7", "mqtt", "i2c", "gpio", "1wire", "spi", "sim"];
const TAG_FIELDS: [&str; 13] = [
    "source",
    "simulate",
    "derived",
    "type",
    "unit",
    "description",
    "scan_rate",
    "deadband",
    "range",
    "scaling",
    "signal",
    "alarms",
    EVIDENCE,
];
const ALARM_FIELDS: [&str; 13] = [
    "limit",
    "state",
    "priority",
    "message",
    "deadband",
    "on_delay",
    "off_delay",
    "suppressed_when",
    "adjustable",
    "cause",
    "consequence",
    "operator_action",
    EVIDENCE,
];
const COMMAND_FIELDS: [&str; 13] = [
    "target",
    "type",
    "unit",
    "description",
    "requires_role",
    "requires_confirm",
    "cooldown",
    "limits",
    "max_step",
    "feedback_tag",
    "feedback_timeout",
    "feedback_tolerance",
    EVIDENCE,
];
const CONNECTION_FIELDS: [&str; 11] =
    ["host", "port", "unit", "order", "timeout", "retries", "max_block", "max_gap", "concurrency", "serial", EVIDENCE];
const ROLES: [&str; 4] = ["viewer", "operator", "engineer", "admin"];

#[derive(Clone, Copy)]
enum Visit {
    OnStack,
    Done,
}

struct Pending {
    file: String,
    path: String,
    span: Span,
    expr: Expr,
    want: Type,
    tag: Option<String>,
}

struct Validator<'a> {
    files: &'a Files,
    diags: Vec<Diagnostic>,
    project: Project,
    pending: Vec<Pending>,
    feedback: Vec<FeedbackRef>,
    commands: BTreeSet<String>,
    max_blocks: BTreeMap<String, Option<Option<f64>>>,
    modbus: Vec<ModbusUse>,
}

#[derive(Clone)]
struct FeedbackRef {
    file: String,
    path: String,
    span: Span,
    tag: String,
    ty: Option<TagType>,
    unit: Option<String>,
}

struct ModbusUse {
    file: String,
    path: String,
    span: Span,
    host: String,
    width: Option<usize>,
}

type Alarms = (Vec<NamedAlarm>, BTreeMap<String, AlarmInfo>, Vec<Setting>);

pub struct Checked {
    pub report: Report,
    pub project: Project,
}

#[must_use]
pub fn validate(files: &Files) -> Report {
    check(files).report
}

pub const TELEGRAM_TOKEN_VARIABLE: &str = "IRON_TELEGRAM_TOKEN";

#[must_use]
pub fn missing_secrets(files: &Files, is_set: impl Fn(&str) -> bool) -> Vec<Diagnostic> {
    let mut v = Validator::new(files);
    let file = NOTIFICATIONS_FILE;
    let telegram = files.get(file).and_then(|src| yaml::parse(src).0).and_then(|root| {
        let recipients = root.get("recipients")?.entries()?.to_vec();
        recipients.into_iter().find_map(|r| {
            let address = r.value.entries()?.iter().find(|a| a.key == "telegram")?.key_span;
            Some((format!("recipients.{}.telegram", r.key), address))
        })
    });
    if let Some((path, span)) = telegram.filter(|_| !is_set(TELEGRAM_TOKEN_VARIABLE)) {
        let message = format!("a recipient is reached through Telegram, but {TELEGRAM_TOKEN_VARIABLE} is not set");
        let hint = format!(
            "Set the bot's token in the server's environment: `read -rs {TELEGRAM_TOKEN_VARIABLE} && export {TELEGRAM_TOKEN_VARIABLE}` in a shell, or an EnvironmentFile only its owner can read for a service. It never goes in config/. To send nothing, remove {file}."
        );
        v.report(diag::MISSING_SECRET, file, &path, span, &message, &hint);
    }
    v.diags
}

#[must_use]
pub fn check<'a>(files: &'a Files) -> Checked {
    let mut v = Validator::new(files);
    for (file, src) in files.iter().filter(|(f, _)| f.ends_with(".yaml") || f.ends_with(".yml")) {
        let handler: fn(&mut Validator<'a>, &str, &Node) = match file.as_str() {
            f if f.starts_with("config/tags/") => Validator::tag_file,
            f if f.starts_with("config/commands/") => Validator::command_file,
            "config/connections.yaml" => Validator::connections,
            "config/historian.yaml" => Validator::historian,
            NOTIFICATIONS_FILE => Validator::notifications,
            f if f.starts_with("config/") => {
                let hint = "The current build checks tags, commands, connections, the historian, and notifications only.";
                v.report(diag::NOT_VALIDATED, file, "", Span::default(), "this file is not validated yet", hint);
                continue;
            }
            _ => continue,
        };
        if let Some(root) = v.read(file, src) {
            handler(&mut v, file, &root);
        }
    }
    v.check_expressions();
    v.order_derived();
    v.check_feedback();
    v.check_modbus_connections();
    v.diags.sort_by_key(|d| (d.location.file.clone(), d.location.line, d.location.col));
    let report = Report { tags: v.project.tags.len(), commands: v.commands.len(), diagnostics: v.diags };
    Checked { report, project: v.project }
}

impl<'a> Validator<'a> {
    fn new(files: &'a Files) -> Validator<'a> {
        Validator {
            files,
            diags: Vec::new(),
            project: Project::default(),
            pending: Vec::new(),
            feedback: Vec::new(),
            commands: BTreeSet::new(),
            max_blocks: BTreeMap::new(),
            modbus: Vec::new(),
        }
    }

    fn report(&mut self, rule: Rule, file: &str, path: &str, span: Span, message: &str, hint: &str) {
        let src = self.files.get(file).map_or("", String::as_str);
        let (line, col) = yaml::line_col(src, span.start);
        let (end_line, end_col) = yaml::line_col(src, span.end.max(span.start));
        self.diags.push(Diagnostic {
            code: rule.code,
            severity: rule.severity(),
            location: Location { file: file.into(), path: path.into(), line, col, end_line, end_col },
            message: message.into(),
            hint: hint.into(),
            requirement: rule.requirement,
            docs: rule.docs,
        });
    }

    fn declaration(&mut self, file: &str, entry: &Entry, defaults: Vec<Setting>, overrides: Vec<Setting>) -> Option<Declaration> {
        let src = self.files.get(file).map_or("", String::as_str);
        let (line, col) = yaml::line_col(src, entry.key_span.start);
        let written =
            entry.value.entries().unwrap_or_default().iter().map(|e| Member { key: e.key.clone(), value: e.value.to_value() }).collect();
        match Declaration::new(Position { file: file.into(), line, col }, written, defaults, overrides) {
            Ok(declaration) => Some(declaration),
            Err(Misplaced::NoParent(field) | Misplaced::NotWritten(field) | Misplaced::AlreadyWritten(field)) => {
                let path = format!("{}.{}", entry.key, field.dotted());
                let message = format!("`{}` has no place for the value the model holds", field.dotted());
                let hint = "Write the enclosing entry as a mapping.";
                self.report(diag::BAD_VALUE, file, &path, entry.key_span, &message, hint);
                None
            }
        }
    }

    fn read(&mut self, file: &str, src: &str) -> Option<Node> {
        let (root, problems) = yaml::parse(src);
        let clean = problems.is_empty();
        for p in problems {
            let (rule, hint) = if p.syntax {
                (diag::YAML_SYNTAX, "Fix the YAML syntax; nothing else in this file was checked.")
            } else {
                (diag::YAML_SUBSET, "IRON reads a subset of YAML that programs can edit without losing comments. Write the value out in full; use a device type for repetition.")
            };
            self.report(rule, file, &p.path, p.span, &p.message, hint);
        }
        root.filter(|_| clean)
    }

    fn section<'n>(&mut self, file: &str, path: &str, entry: &'n Entry, what: &str) -> &'n [Entry] {
        if entry.key.starts_with('_') {
            let message = "names beginning with '_' are reserved for IRON's system tags";
            self.report(diag::RESERVED_NAME, file, path, entry.key_span, message, "Choose another name.");
            return &[];
        }
        entry.value.entries().unwrap_or_else(|| {
            let hint = "Write the name, a colon, and its fields indented below.";
            self.report(diag::BAD_VALUE, file, path, entry.key_span, &format!("{what} must be a mapping"), hint);
            &[]
        })
    }

    fn fields(&mut self, file: &str, path: &str, fields: &[Entry], known: &[&str], forbidden: Option<(&str, Rule, &str, &str)>) {
        for f in fields {
            let at = format!("{path}.{}", f.key);
            match forbidden {
                Some((name, rule, message, hint)) if f.key == name => self.report(rule, file, &at, f.key_span, message, hint),
                _ if !known.contains(&f.key.as_str()) => {
                    let hint = format!("Known fields: {}.", known.join(", "));
                    self.report(diag::UNKNOWN_FIELD, file, &at, f.key_span, &format!("unknown field '{}'", f.key), &hint);
                }
                _ if f.key == EVIDENCE => self.evidence(file, &at, f),
                _ => {}
            }
        }
    }

    fn evidence(&mut self, file: &str, path: &str, field: &Entry) {
        let hint = format!(
            "Write `evidence: {{ document: <a path, a URL, or a document code>, at: <p. 47, or sheet and row>, quote: <at most {QUOTE_MAX_CHARS} characters> }}`; only `document` is required."
        );
        let Some(keys) = field.value.entries() else {
            self.report(diag::EVIDENCE, file, path, field.value.span, "`evidence` must be a mapping", &hint);
            return;
        };
        for k in keys {
            let at = format!("{path}.{}", k.key);
            let text = k.value.as_str().map(str::trim);
            let message = if !EVIDENCE_KEYS.contains(&k.key.as_str()) {
                format!("unknown evidence key '{}'", k.key)
            } else if text.is_none_or(str::is_empty) {
                format!("`{}` must be one non-empty value", k.key)
            } else if k.key == EVIDENCE_QUOTE && text.is_some_and(|q| q.chars().count() > QUOTE_MAX_CHARS) {
                format!("`quote` is longer than {QUOTE_MAX_CHARS} characters")
            } else {
                continue;
            };
            self.report(diag::EVIDENCE, file, &at, k.key_span, &message, &hint);
        }
        if field.value.get(EVIDENCE_DOCUMENT).is_none() {
            self.report(diag::EVIDENCE, file, path, field.key_span, "`evidence` needs a `document`", &hint);
        }
    }

    fn durations(&mut self, file: &str, base: &str, node: &Node, keys: &[&str]) {
        for key in keys {
            if let Some(n) = node.get(key).filter(|n| n.as_millis().is_none()) {
                let hint = "Write digits, an optional fraction, and a unit with nothing between: 500ms, 5s, 4.1m, 1h.";
                self.report(diag::DURATION, file, &format!("{base}.{key}"), n.span, "not a duration", hint);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn numbers(&mut self, rule: Rule, file: &str, base: &str, node: &Node, keys: &[&str], (min, max): (f64, f64), whole: bool) {
        for key in keys {
            let Some(n) = node.get(key) else { continue };
            if !n.as_f64().is_some_and(|v| v >= min && v <= max && (!whole || v.fract() == 0.0)) {
                let kind = if whole { "a whole number" } else { "a number" };
                let range = if max.is_finite() { format!("from {min} to {max}") } else { format!("{min} or greater") };
                let message = format!("`{key}` must be {kind}, {range}");
                self.report(rule, file, &format!("{base}.{key}"), n.span, &message, "Correct the value.");
            }
        }
    }

    fn pair(&mut self, file: &str, path: &str, node: &Node, ordered: bool) -> Option<(f64, f64)> {
        let pair = match node.items() {
            Some([a, b]) => a.as_f64().zip(b.as_f64()),
            _ => None,
        };
        let valid = pair.filter(|(a, b)| a != b && (!ordered || a < b));
        if valid.is_none() {
            let need = if ordered { "two numbers [min, max] with min < max" } else { "two different numbers" };
            self.report(diag::BAD_VALUE, file, path, node.span, &format!("expected {need}"), "Example: [0, 200]");
        }
        valid
    }

    fn tag_type(&mut self, rule: Rule, file: &str, path: &str, entry: &Entry) -> Option<TagType> {
        let ty = entry.value.get("type").and_then(Node::as_str).and_then(TagType::parse);
        if ty.is_none() {
            let span = entry.value.get("type").map_or(entry.key_span, |n| n.span);
            self.report(rule, file, path, span, "missing or unknown `type`", &format!("Use {}.", TagType::NAMES));
        }
        ty
    }

    fn tag_file(&mut self, file: &str, root: &Node) {
        for area in root.entries().unwrap_or_default() {
            if area.key == "instances" {
                let hint = "Write the tags out for now; device-type expansion is on the roadmap.";
                self.report(diag::NOT_IMPLEMENTED, file, "instances", area.key_span, "device types are not implemented yet", hint);
                continue;
            }
            for tag in self.section(file, &area.key, area, "an area") {
                let path = format!("{}.{}", area.key, tag.key);
                if !self.section(file, &path, tag, "a tag").is_empty() {
                    self.tag(file, &path, tag);
                }
            }
        }
    }

    fn tag(&mut self, file: &str, path: &str, entry: &Entry) {
        let at = |field: &str| format!("{path}.{field}");
        let node = &entry.value;
        let target = (
            "target",
            diag::TARGET_IN_TAG,
            "a tag cannot have a writable target",
            "Tags are read-only. Declare the write as a command in config/commands/.",
        );
        self.fields(file, path, node.entries().unwrap_or_default(), &TAG_FIELDS, Some(target));

        let ty = self.tag_type(diag::BAD_VALUE, file, path, entry);
        if ty.is_some() && self.project.tags.contains_key(path) {
            let hint = "A tag path must be unique across the project. Rename one of them.";
            self.report(diag::DUPLICATE_TAG, file, path, entry.key_span, "this tag is already defined", hint);
            return;
        }
        let numeric = ty.is_some_and(|t| t != TagType::Bool);
        let mut derived = None;
        match (node.get("source"), node.get("derived")) {
            (Some(_), Some(_)) => {
                let hint = "Keep one: `source` for a signal read from a device, `derived` for a value computed from other tags.";
                self.report(diag::SOURCE_XOR, file, path, entry.key_span, "a tag has both `source` and `derived`", hint);
            }
            (None, None) => {
                let hint = "Add `source:` with the signal address, or `derived:` with an expression.";
                self.report(diag::SOURCE_XOR, file, path, entry.key_span, "a tag needs `source` or `derived`", hint);
            }
            (Some(source), None) => {
                self.source(file, &at("source"), source, ty, false);
                self.durations(file, path, node, &["scan_rate"]);
            }
            (None, Some(d)) => {
                if let Some(rate) = node.get("scan_rate") {
                    let hint = "A derived tag is evaluated whenever one of its inputs changes. Remove the field.";
                    self.report(diag::BAD_VALUE, file, &at("scan_rate"), rate.span, "`scan_rate` is not allowed on a derived tag", hint);
                }
                derived = self.expression(file, &at("derived"), d);
                if derived.as_ref().is_some_and(|e| e.refs().is_empty()) {
                    let hint = "A derived tag is computed from other tags; write a constant into a dashboard or a scaling instead.";
                    self.report(diag::EXPR_NO_INPUT, file, &at("derived"), d.span, "this expression references no tag", hint);
                    derived = None;
                }
                if let (Some(expr), Some(t)) = (&derived, ty) {
                    let (expr, want, tag) = (expr.clone(), t.expr_type(), Some(path.into()));
                    self.pending.push(Pending { file: file.into(), path: at("derived"), span: d.span, expr, want, tag });
                }
            }
        }

        let simulate = node.get("simulate").and_then(|s| self.simulate(file, &at("simulate"), s, node, ty));

        self.numbers(diag::BAD_VALUE, file, path, node, &["deadband"], (0.0, f64::INFINITY), false);
        let range = node.get("range").and_then(|n| self.pair(file, &at("range"), n, true));
        if numeric && node.get("range").is_none() {
            let hint = "Add `range: [min, max]` in engineering units — it bounds alarm limits and flags implausible values.";
            self.report(diag::MISSING_RANGE, file, path, entry.key_span, "a numeric tag needs `range`", hint);
        }
        if numeric && node.get("unit").is_none() {
            let hint = "Add `unit:` so operators see what the number means.";
            self.report(diag::MISSING_UNIT, file, path, entry.key_span, "no `unit`", hint);
        }
        let mut scaling = None;
        if let Some(s) = node.get("scaling") {
            let mut sides = Vec::new();
            for side in ["raw", "engineering"] {
                match s.get(side) {
                    Some(n) => sides.push(self.pair(file, &at(&format!("scaling.{side}")), n, false)),
                    None => {
                        let hint = "Write `scaling: { raw: [a, b], engineering: [c, d] }`.";
                        self.report(diag::BAD_VALUE, file, &at("scaling"), s.span, &format!("`scaling` needs `{side}`"), hint);
                    }
                }
            }
            if let [Some(raw), Some(engineering)] = sides[..] {
                scaling = Some(Scaling { raw, engineering });
            }
        }
        let (alarms, alarm_info, mut defaults) = node.get("alarms").map_or_else(Alarms::default, |a| self.alarms(file, path, a, ty, range));
        if let Some(ty) = ty {
            let source = node.get("source").and_then(Node::as_str).map(|uri| {
                parse_modbus(uri)
                    .map(Source::Modbus)
                    .or_else(|_| parse_sim(uri).map(Source::Sim))
                    .unwrap_or_else(|_| Source::Unsupported(uri.to_string()))
            });
            let scan_rate = node.get("source").map(|_| node.get("scan_rate").and_then(Node::as_millis).unwrap_or(DEFAULT_SCAN_RATE));
            if let (Some(rate), None) = (scan_rate, node.get("scan_rate")) {
                defaults.push(Setting { field: Field::Direct("scan_rate"), value: Value::Raw(rate.text()) });
            }
            let mut overrides = Vec::new();
            let written_deadband = node.get("deadband").and_then(Node::as_f64);
            let deadband = if ty == TagType::Bool { BOOL_DEADBAND } else { written_deadband.unwrap_or(DEFAULT_DEADBAND) };
            match (node.get("deadband"), written_deadband) {
                (None, _) => defaults.push(Setting { field: Field::Direct("deadband"), value: Value::Raw(deadband.to_string()) }),
                (Some(n), Some(written)) if ty == TagType::Bool && written != BOOL_DEADBAND => {
                    let message = format!("`deadband` {written} does not apply to a bool tag; it publishes on every change");
                    let hint = "Remove `deadband:` from this tag.";
                    self.report(diag::BOOL_DEADBAND, file, &at("deadband"), n.span, &message, hint);
                    overrides.push(Setting { field: Field::Direct("deadband"), value: Value::Raw(deadband.to_string()) });
                }
                _ => {}
            }
            let text = |key: &str| node.get(key).and_then(Node::as_str).map(str::to_string);
            let (unit, description, signal) = (text("unit"), text("description"), text("signal"));
            let tag =
                Tag { ty, unit, description, signal, source, simulate, derived, scan_rate, deadband, range, scaling, alarms, alarm_info };
            let Ok(tag_path) = TagPath::parse(path) else {
                let hint = "Give the area and the tag a name each; the path is <area>.<tag>.";
                self.report(diag::BAD_VALUE, file, path, entry.key_span, "a tag path segment cannot be empty", hint);
                return;
            };
            if let Some(declaration) = self.declaration(file, entry, defaults, overrides) {
                self.project.declared.tags.insert(tag_path.clone(), declaration);
            }
            self.project.tags.insert(tag_path, tag);
        }
    }

    fn source(&mut self, file: &str, path: &str, node: &Node, ty: Option<TagType>, writable: bool) {
        let (rule, what) = if writable { (diag::COMMAND, "target") } else { (diag::UNKNOWN_SCHEME, "source") };
        let scheme = node.as_str().and_then(|uri| uri.split_once("://")).map(|(s, _)| s);
        if !scheme.is_some_and(|s| SCHEMES.contains(&s)) {
            let hint = format!("Write a URI such as modbus://plc_01/holding/0x1000. Known schemes: {}.", SCHEMES.join(", "));
            self.report(rule, file, path, node.span, &format!("unknown {what} scheme"), &hint);
            return;
        }
        if scheme == Some("sim") && !writable {
            self.sim_source(file, path, node, ty);
            return;
        }
        if scheme != Some("modbus") {
            return;
        }
        match parse_modbus(node.as_str().unwrap_or_default()) {
            Ok(m) => {
                if m.bit.is_some() && ty.is_some_and(|t| t != TagType::Bool) {
                    let hint = "Remove `?bit=` or make the tag `type: bool`.";
                    self.report(diag::BAD_ADDRESS, file, path, node.span, "`bit` applies to bool tags only", hint);
                }
                if !writable {
                    let width = ty.map(|t| if matches!(m.table, Table::Coil | Table::Discrete) { 1 } else { t.register_count() });
                    self.modbus.push(ModbusUse { file: file.into(), path: path.into(), span: node.span, host: m.host.clone(), width });
                }
                if writable && !matches!(m.table, Table::Coil | Table::Holding) {
                    let hint = "A command can write a `coil` or a `holding` register.";
                    self.report(diag::COMMAND, file, path, node.span, "this Modbus table is read-only", hint);
                }
            }
            Err(SourceError::DatasheetNotation { suggested }) => {
                let hint = format!("Source addresses are zero-based protocol addresses. This one is most likely {suggested} (0x{suggested:04X}). If you mean the literal address, write it in hexadecimal.");
                self.report(diag::DATASHEET_ADDR, file, path, node.span, "datasheet address notation is not accepted", &hint);
            }
            Err(SourceError::Syntax(message)) => {
                let hint = "Expected modbus://<host>/<table>/<address>[?bit=<n>][&order=<order>].";
                self.report(diag::BAD_ADDRESS, file, path, node.span, &message, hint);
            }
            Err(SourceError::Scheme) => {}
        }
    }

    fn sim_source(&mut self, file: &str, path: &str, node: &Node, ty: Option<TagType>) {
        self.generator(file, path, node, ty, parse_sim(node.as_str().unwrap_or_default()), SIM_GRAMMAR);
    }

    fn simulate(&mut self, file: &str, path: &str, node: &Node, tag: &Node, ty: Option<TagType>) -> Option<Generator> {
        let misplaced = match (tag.get("source").and_then(Node::as_str), tag.get("derived")) {
            (_, Some(_)) => Some((
                "`simulate` is not allowed on a derived tag",
                "A derived tag is computed from its inputs, and so is its simulation. Give `simulate` to the inputs instead.",
            )),
            (Some(uri), None) if uri.starts_with("sim://") => Some((
                "this tag's source is already a simulation",
                "Keep one: remove `simulate`, or give the tag its device `source` and keep `simulate` for iron dev.",
            )),
            _ => None,
        };
        if let Some((message, hint)) = misplaced {
            self.report(diag::SIMULATE_PLACE, file, path, node.span, message, hint);
            return None;
        }
        let parsed = node.as_str().map_or(Err(SourceError::Syntax("`simulate` takes a generator as text".into())), Generator::parse);
        let grammar = SIM_GRAMMAR.replace("sim://", "");
        self.generator(file, path, node, ty, parsed.clone(), &grammar).then_some(()).and(parsed.ok())
    }

    fn generator(
        &mut self,
        file: &str,
        path: &str,
        node: &Node,
        ty: Option<TagType>,
        parsed: Result<Generator, SourceError>,
        grammar: &str,
    ) -> bool {
        match parsed {
            Ok(generator) => {
                if !ty.is_some_and(|t| t.expr_type() != generator.kind()) {
                    return true;
                }
                let (message, hint) = match generator.kind() {
                    Type::Bool => {
                        ("this generator produces true/false, but the tag is numeric", "Use numeric values, or make the tag `type: bool`.")
                    }
                    Type::Number => (
                        "this generator produces numbers, but the tag is `bool`",
                        "For a bool tag use step or cycle with true/false values, such as sim://cycle:10s:false:true.",
                    ),
                };
                self.report(diag::SIM_TYPE, file, path, node.span, message, hint);
                false
            }
            Err(SourceError::Syntax(message)) => {
                self.report(diag::SIM_SOURCE, file, path, node.span, &message, &format!("Expected {grammar}."));
                false
            }
            Err(SourceError::Scheme | SourceError::DatasheetNotation { .. }) => false,
        }
    }

    fn alarms(&mut self, file: &str, tag: &str, node: &Node, ty: Option<TagType>, range: Option<(f64, f64)>) -> Alarms {
        let base = format!("{tag}.alarms");
        let is_bool = ty == Some(TagType::Bool);
        let mut defs = Vec::new();
        let mut infos = BTreeMap::new();
        let mut defaults = Vec::new();
        let mut limits: BTreeMap<usize, f64> = BTreeMap::new();
        let Some(alarms) = node.entries() else {
            self.report(
                diag::ALARM_FIELDS,
                file,
                &base,
                node.span,
                "`alarms` must be a mapping",
                "Write `alarms:` followed by named alarms.",
            );
            return (defs, infos, defaults);
        };
        for a in alarms {
            let path = format!("{base}.{}", a.key);
            let at = |field: &str| format!("{path}.{field}");
            let level = LEVELS.iter().position(|l| *l == a.key);
            if ty.is_some() && !is_bool && level.is_none() {
                let message = "an alarm on a numeric tag must be named low_low, low, high, or high_high";
                let hint = "The name gives the direction: high alarms fire at or above the limit, low alarms at or below it.";
                self.report(diag::ALARM_NAME, file, &path, a.key_span, message, hint);
                continue;
            }
            let action = (
                "action",
                diag::ALARM_ACTION,
                "an alarm cannot act",
                "Alarms notify people. Put protective logic in the PLC, and let an operator send the command.",
            );
            self.fields(file, &path, a.value.entries().unwrap_or_default(), &ALARM_FIELDS, Some(action));
            let get = |name: &str| a.value.get(name);

            let condition = match (get("limit"), get("state")) {
                (Some(l), None) if !is_bool => {
                    let limit = l.as_f64();
                    match (limit, range) {
                        (Some(v), Some((min, max))) if v < min || v > max => {
                            let message = format!("alarm {} ({v}) lies outside range [{min}, {max}]", a.key);
                            let hint = "Alarm limits MUST lie inside range: widen the range if the sensor supports it, or move the limit.";
                            self.report(diag::ALARM_RANGE, file, &at("limit"), l.span, &message, hint);
                        }
                        (None, _) => {
                            let hint = "Give the threshold in engineering units.";
                            self.report(diag::ALARM_FIELDS, file, &at("limit"), l.span, "`limit` must be a number", hint);
                        }
                        _ => {}
                    }
                    limit.zip(level).and_then(|(v, i)| {
                        limits.insert(i, v);
                        AlarmDef::level(&a.key, v)
                    })
                }
                (None, Some(s)) if is_bool => {
                    if s.as_bool().is_none() {
                        let hint = "Name the state that is the alarm.";
                        self.report(diag::ALARM_FIELDS, file, &at("state"), s.span, "`state` must be true or false", hint);
                    }
                    s.as_bool().map(Condition::State)
                }
                _ => {
                    if ty.is_some() {
                        let (message, hint) = if is_bool {
                            (
                                "an alarm on a bool tag needs `state` and no `limit`",
                                "Write `state: true` or `state: false` — the alarming state.",
                            )
                        } else {
                            (
                                "an alarm on a numeric tag needs `limit` and no `state`",
                                "Write `limit:` with the threshold in engineering units.",
                            )
                        };
                        self.report(diag::ALARM_FIELDS, file, &path, a.key_span, message, hint);
                    }
                    None
                }
            };
            if get("priority").is_none() {
                let hint = "Add `priority:` from 1 (critical) to 4 (low).";
                self.report(diag::ALARM_FIELDS, file, &path, a.key_span, "missing `priority`", hint);
            }
            self.numbers(diag::ALARM_FIELDS, file, &path, &a.value, &["priority"], (1.0, 4.0), true);
            self.numbers(diag::ALARM_FIELDS, file, &path, &a.value, &["deadband"], (0.0, f64::INFINITY), false);
            if get("message").and_then(Node::as_str).is_none_or(str::is_empty) {
                let hint = "Add `message:` — what the operator sees.";
                self.report(diag::ALARM_FIELDS, file, &path, a.key_span, "missing `message`", hint);
            }
            if let Some(n) = get("adjustable").filter(|n| n.as_bool().is_none()) {
                self.report(
                    diag::ALARM_FIELDS,
                    file,
                    &at("adjustable"),
                    n.span,
                    "`adjustable` must be true or false",
                    "Write true or false.",
                );
            }
            self.durations(file, &path, &a.value, &["on_delay", "off_delay"]);
            let mut suppressed_when = None;
            if let Some(c) = get("suppressed_when") {
                if let Some(expr) = self.expression(file, &at("suppressed_when"), c) {
                    let path = at("suppressed_when");
                    suppressed_when = Some(expr.clone());
                    self.pending.push(Pending { file: file.into(), path, span: c.span, expr, want: Type::Bool, tag: None });
                }
            }
            let text = |key: &str| get(key).and_then(Node::as_str).map(str::to_string);
            let adjustable = get("adjustable").and_then(Node::as_bool).unwrap_or(DEFAULT_ADJUSTABLE);
            let on_delay = get("on_delay").and_then(Node::as_millis).unwrap_or(DEFAULT_ON_DELAY);
            let off_delay = get("off_delay").and_then(Node::as_millis).unwrap_or(DEFAULT_OFF_DELAY);
            let alarm_deadband = get("deadband").and_then(Node::as_f64).unwrap_or(DEFAULT_ALARM_DEADBAND);
            if a.value.entries().is_some() {
                let mut default = |field: &'static str, value: String| {
                    if get(field).is_none() {
                        defaults.push(Setting { field: Field::InAlarm { alarm: a.key.clone(), field }, value: Value::Raw(value) });
                    }
                };
                default("adjustable", adjustable.to_string());
                default("on_delay", on_delay.text());
                default("off_delay", off_delay.text());
                if !is_bool {
                    default("deadband", alarm_deadband.to_string());
                }
            }
            let priority = get("priority").and_then(Node::as_f64).filter(|p| p.fract() == 0.0 && (1.0..=4.0).contains(p));
            if let (Some(_), Some(priority)) = (&condition, priority) {
                let info = AlarmInfo {
                    priority: priority as u8,
                    message: text("message").unwrap_or_default(),
                    suppressed_when,
                    cause: text("cause"),
                    consequence: text("consequence"),
                    operator_action: text("operator_action"),
                    adjustable,
                };
                infos.insert(a.key.clone(), info);
            }
            if let Some(condition) = condition {
                let def = AlarmDef { condition, deadband: alarm_deadband, on_delay, off_delay };
                defs.push(NamedAlarm { name: a.key.clone(), def });
            }
        }
        let ordered: Vec<f64> = limits.into_values().collect();
        if ordered.windows(2).any(|w| w[0] >= w[1]) {
            let hint = "Limits MUST satisfy low_low < low < high < high_high.";
            self.report(diag::ALARM_ORDER, file, &base, node.span, "alarm limits are out of order", hint);
        }
        (defs, infos, defaults)
    }

    fn command_file(&mut self, file: &str, root: &Node) {
        for area in root.entries().unwrap_or_default() {
            for cmd in self.section(file, &area.key, area, "an area") {
                let path = format!("{}.{}", area.key, cmd.key);
                let at = |field: &str| format!("{path}.{field}");
                let fields = self.section(file, &path, cmd, "a command");
                if fields.is_empty() {
                    continue;
                }
                if !self.commands.insert(path.clone()) {
                    let hint = "A command path must be unique across the project.";
                    self.report(diag::COMMAND, file, &path, cmd.key_span, "this command is already defined", hint);
                    continue;
                }
                self.fields(file, &path, fields, &COMMAND_FIELDS, None);
                let get = |name: &str| cmd.value.get(name);
                let ty = self.tag_type(diag::COMMAND, file, &path, cmd);
                let target = match get("target") {
                    Some(t) => {
                        self.source(file, &at("target"), t, ty, true);
                        self.command_target(file, &at("target"), t)
                    }
                    None => {
                        let hint = "Add `target:` with the writable address.";
                        self.report(diag::COMMAND, file, &path, cmd.key_span, "a command needs `target`", hint);
                        None
                    }
                };
                if let Some(r) = get("requires_role").filter(|r| !r.as_str().is_some_and(|s| ROLES.contains(&s))) {
                    let hint = "Use viewer, operator, engineer, or admin.";
                    self.report(diag::COMMAND, file, &at("requires_role"), r.span, "unknown role", hint);
                }
                if let Some(c) = get("requires_confirm").filter(|c| c.as_bool().is_none()) {
                    let message = "`requires_confirm` must be true or false";
                    self.report(diag::COMMAND, file, &at("requires_confirm"), c.span, message, "Write true or false.");
                }
                self.durations(file, &path, &cmd.value, &["cooldown", "feedback_timeout"]);
                let limits = get("limits").and_then(|l| self.pair(file, &at("limits"), l, true));
                self.numbers(diag::COMMAND, file, &path, &cmd.value, &["max_step"], (f64::MIN_POSITIVE, f64::INFINITY), false);
                self.numbers(diag::COMMAND_FEEDBACK, file, &path, &cmd.value, &["feedback_tolerance"], (0.0, f64::INFINITY), false);
                if let Some(f) = get("feedback_tag") {
                    let tag = f.as_str().unwrap_or_default().into();
                    let unit = get("unit").and_then(Node::as_str).map(str::to_string);
                    self.feedback.push(FeedbackRef { file: file.into(), path: at("feedback_tag"), span: f.span, tag, ty, unit });
                }
                self.command_shape(file, &path, &cmd.value, ty, limits);
                let text = |key: &str| get(key).and_then(Node::as_str).map(str::to_string);
                let mut def = ty.map(CommandDef::new);
                if let Some(def) = &mut def {
                    def.requires_role = text("requires_role").as_deref().and_then(Role::parse).unwrap_or(DEFAULT_REQUIRES_ROLE);
                    def.requires_confirm = get("requires_confirm").and_then(Node::as_bool).unwrap_or(DEFAULT_REQUIRES_CONFIRM);
                    def.cooldown = get("cooldown").and_then(Node::as_millis);
                    def.limits = limits;
                    def.max_step = get("max_step").and_then(Node::as_f64);
                    def.feedback_tag = text("feedback_tag").and_then(|t| TagPath::parse(&t).ok());
                    def.feedback_timeout = get("feedback_timeout").and_then(Node::as_millis).unwrap_or(DEFAULT_FEEDBACK_TIMEOUT);
                    def.feedback_tolerance = get("feedback_tolerance").and_then(Node::as_f64);
                    def.ttl = COMMAND_TTL;
                }
                let defaults = def.as_ref().map(|d| command_defaults(d, &|key| get(key).is_some())).unwrap_or_default();
                let declaration = self.declaration(file, cmd, defaults, Vec::new());
                let Ok(command_path) = CommandPath::parse(&path) else { continue };
                if let Some(declaration) = declaration {
                    self.project.declared.commands.insert(command_path.clone(), declaration);
                }
                let (Some(def), Some(target)) = (def, target) else { continue };
                let command = Command { def, target, unit: text("unit"), description: text("description") };
                self.project.commands.insert(command_path, command);
            }
        }
    }

    fn command_target(&mut self, file: &str, path: &str, node: &Node) -> Option<Source> {
        let uri = node.as_str()?;
        let (scheme, _) = uri.split_once("://")?;
        if !SCHEMES.contains(&scheme) {
            return None;
        }
        if scheme != "modbus" {
            let message = format!("no driver writes {scheme}:// targets yet");
            let hint = if scheme == "sim" {
                "A command writes a device. Give the device's modbus:// address; under --sim and iron dev the simulator stands in for it."
            } else {
                "Write commands to modbus:// targets; the other drivers read only for now."
            };
            self.report(diag::COMMAND_TARGET, file, path, node.span, &message, hint);
            return None;
        }
        let source = parse_modbus(uri).ok()?;
        if source.bit.is_some() {
            let hint = "Write a coil, or a whole holding register. IRON never read-modify-writes a register, because the device may change the other bits in between.";
            self.report(diag::COMMAND_TARGET, file, path, node.span, "a command cannot write one bit of a register", hint);
            return None;
        }
        Some(Source::Modbus(source))
    }

    fn command_shape(&mut self, file: &str, path: &str, node: &Node, ty: Option<TagType>, limits: Option<(f64, f64)>) {
        let at = |field: &str| format!("{path}.{field}");
        let span = |field: &str| node.get(field).map(|n| n.span);
        if ty == Some(TagType::Bool) {
            for field in ["limits", "max_step", "feedback_tolerance"] {
                if let Some(s) = span(field) {
                    let message = format!("`{field}` applies to numeric commands; this one writes a bool");
                    self.report(
                        diag::COMMAND_LIMITS,
                        file,
                        &at(field),
                        s,
                        &message,
                        "Remove the field; a bool command writes true or false.",
                    );
                }
            }
        }
        if let (Some(ty), Some((low, high)), Some(s)) = (ty.filter(|t| *t != TagType::Bool), limits, span("limits")) {
            let fits = |n: f64| hold_value(ty, DomainValue::Number(n)).is_ok_and(|held| held == DomainValue::Number(n));
            if !fits(low) || !fits(high) {
                let message = "a limit cannot be written as the command's type";
                let hint = "Give limits the type can hold exactly: whole numbers inside the integer type's range.";
                self.report(diag::COMMAND_LIMITS, file, &at("limits"), s, message, hint);
            }
        }
        let feedback = node.get("feedback_tag").is_some();
        if let (Some(s), false) = (span("max_step"), feedback) {
            let message = "`max_step` needs `feedback_tag`: a step is measured from the process's current value";
            let hint = "Add feedback_tag: naming the tag that reads back what this command sets, or remove max_step.";
            self.report(diag::COMMAND_FEEDBACK, file, &at("max_step"), s, message, hint);
        }
        if let (Some(s), false) = (span("feedback_tolerance"), feedback) {
            let hint = "Add feedback_tag:, or remove feedback_tolerance.";
            self.report(diag::COMMAND_FEEDBACK, file, &at("feedback_tolerance"), s, "`feedback_tolerance` needs `feedback_tag`", hint);
        }
        if let Some(n) = node.get("feedback_timeout").filter(|n| n.as_millis() == Some(Millis::ZERO)) {
            let hint = "Give the time the process needs to reach the new state, such as 30s.";
            self.report(diag::COMMAND_FEEDBACK, file, &at("feedback_timeout"), n.span, "`feedback_timeout` must be longer than zero", hint);
        }
    }

    fn connections(&mut self, file: &str, root: &Node) {
        const WHOLE: [(&str, (f64, f64)); 6] = [
            ("port", (1.0, MAX_PORT as f64)),
            ("unit", (0.0, 255.0)),
            ("retries", (0.0, 100.0)),
            ("max_block", (1.0, MAX_REGISTERS as f64)),
            ("max_gap", (0.0, MAX_REGISTERS as f64)),
            ("concurrency", (1.0, 64.0)),
        ];
        for c in root.entries().unwrap_or_default() {
            if !is_path_segment(&c.key) {
                let message = format!("connection alias `{}` is not a path segment", c.key);
                let hint = format!("Use lowercase letters, digits, and `_`, starting with a letter, such as `{}`.", Alias::of_host(&c.key));
                self.report(diag::ALIAS_NAME, file, &c.key, c.key_span, &message, &hint);
            }
            let fields = self.section(file, &c.key, c, "a connection");
            self.fields(file, &c.key, fields, &CONNECTION_FIELDS, None);
            if let Some(o) = c.value.get("order").filter(|o| o.as_str().and_then(ByteOrder::parse).is_none()) {
                let hint = format!("Use {}.", ByteOrder::NAMES);
                self.report(diag::CONNECTION, file, &format!("{}.order", c.key), o.span, "unknown byte order", &hint);
            }
            self.durations(file, &c.key, &c.value, &["timeout"]);
            if c.value.get("timeout").and_then(Node::as_millis) == Some(Millis::ZERO) {
                let span = c.value.get("timeout").map_or(c.key_span, |t| t.span);
                self.report(
                    diag::ZERO_TIMEOUT,
                    file,
                    &format!("{}.timeout", c.key),
                    span,
                    "timeout must be greater than zero",
                    "Write a timeout such as 1s.",
                );
            }
            let max_block = c.value.get("max_block").map(|m| m.as_f64().filter(|n| (1.0..=f64::from(MAX_REGISTERS)).contains(n)));
            self.max_blocks.insert(c.key.clone(), max_block);
            let host = c.value.get("host").and_then(Node::as_str).unwrap_or(&c.key);
            let defaults = Connection::literal(host);
            let whole = |key: &str| c.value.get(key).and_then(Node::as_f64).filter(|n| n.fract() == 0.0 && *n >= 0.0);
            let connection = Connection {
                port: whole("port").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.port),
                unit: whole("unit").and_then(|n| u8::try_from(n as u64).ok()).unwrap_or(defaults.unit),
                order: c.value.get("order").and_then(Node::as_str).and_then(ByteOrder::parse).unwrap_or(defaults.order),
                timeout: c.value.get("timeout").and_then(Node::as_millis).unwrap_or(defaults.timeout),
                retries: whole("retries").and_then(|n| u32::try_from(n as u64).ok()).unwrap_or(defaults.retries),
                max_block: whole("max_block").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_block),
                max_gap: whole("max_gap").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_gap),
                ..defaults
            };
            let written = |key: &str| c.value.get(key).is_some();
            let candidates = [
                ("host", connection.host.clone()),
                ("port", connection.port.to_string()),
                ("unit", connection.unit.to_string()),
                ("order", connection.order.name().to_string()),
                ("timeout", connection.timeout.text()),
                ("retries", connection.retries.to_string()),
                ("max_block", connection.max_block.to_string()),
                ("max_gap", connection.max_gap.to_string()),
            ];
            let defaults = candidates
                .into_iter()
                .filter(|(key, _)| !written(key))
                .map(|(key, value)| Setting { field: Field::Direct(key), value: Value::Raw(value) })
                .collect();
            let declaration = self.declaration(file, c, defaults, Vec::new());
            if let Ok(alias) = Alias::parse(&c.key) {
                self.project.connections.insert(alias.clone(), connection);
                if let Some(declaration) = declaration {
                    self.project.declared.connections.insert(alias, declaration);
                }
            }
            for (key, range) in WHOLE {
                self.numbers(diag::CONNECTION, file, &c.key, &c.value, &[key], range, true);
            }
        }
    }

    fn whole_file(&self, file: &str, root: &Node) -> Option<Declaration> {
        let src = self.files.get(file).map_or("", String::as_str);
        let (line, col) = yaml::line_col(src, root.span.start);
        let written = root.entries().unwrap_or_default().iter().map(|e| Member { key: e.key.clone(), value: e.value.to_value() }).collect();
        Declaration::new(Position { file: file.into(), line, col }, written, Vec::new(), Vec::new()).ok()
    }

    fn historian(&mut self, file: &str, root: &Node) {
        self.project.declared.historian = self.whole_file(file, root);
        let mut retention = Retention::default();
        let mut spans: BTreeMap<String, Span> = BTreeMap::new();
        let mut rejected: BTreeSet<String> = BTreeSet::new();
        let Some(entries) = root.entries() else {
            let hint = "Write `retention:` with the periods indented below it.";
            self.report(diag::HISTORIAN, file, "", root.span, "the historian configuration must be a mapping", hint);
            return;
        };
        for e in entries {
            if e.key != "retention" {
                self.report(diag::HISTORIAN, file, &e.key, e.key_span, &format!("unknown field '{}'", e.key), "Known fields: retention.");
                continue;
            }
            if matches!(e.value.as_str(), Some("" | "null" | "~")) {
                continue;
            }
            let Some(periods) = e.value.entries() else {
                let hint = "Indent the periods below `retention:`, such as `raw: 90d`.";
                self.report(diag::HISTORIAN, file, "retention", e.key_span, "retention must be a mapping", hint);
                continue;
            };
            for p in periods {
                let path = format!("retention.{}", p.key);
                if !Retention::KEYS.contains(&p.key.as_str()) {
                    let hint = format!("Known fields: {}.", Retention::KEYS.join(", "));
                    self.report(diag::HISTORIAN, file, &path, p.key_span, &format!("unknown field '{}'", p.key), &hint);
                    continue;
                }
                let hint = "Write a duration such as 90d or 730d, or `forever`; there is no year unit.";
                match p.value.as_str().and_then(Keep::parse) {
                    Some(Keep::For(Millis::ZERO)) => {
                        rejected.insert(p.key.clone());
                        self.report(diag::HISTORIAN, file, &path, p.value.span, "a retention period of zero keeps nothing", hint)
                    }
                    Some(keep) => {
                        retention.set(&p.key, keep);
                        spans.insert(p.key.clone(), p.value.span);
                    }
                    None => {
                        rejected.insert(p.key.clone());
                        self.report(diag::HISTORIAN, file, &path, p.value.span, "not a retention period", hint);
                    }
                }
            }
        }
        let span = |key: &str| spans.get(key).copied().unwrap_or(root.span);
        if !rejected.contains("raw") && !retention.raw_outlives_widest_bucket() {
            let hint = "Keep raw samples at least 1d: the 1-day rollup is computed from them when the day closes.";
            self.report(diag::RAW_RETENTION, file, "retention.raw", span("raw"), "raw retention is shorter than one day", hint);
        }
        let aggregate_key = |w: iron_domain::history::Width| format!("aggregates_{}", w.name());
        for (coarse, fine) in retention.shorter_than_finer() {
            let key = aggregate_key(coarse);
            if rejected.contains(&key) || rejected.contains(&aggregate_key(fine)) {
                continue;
            }
            let message = format!("{}-aggregates are kept for less time than {}-aggregates", coarse.name(), fine.name());
            let hint = "Keep each coarser rollup at least as long as the finer one; long trends read the coarse ones.";
            self.report(diag::RETENTION_ORDER, file, &format!("retention.{key}"), span(&key), &message, hint);
        }
        self.project.historian = retention;
    }

    fn notifications(&mut self, file: &str, root: &Node) {
        self.project.declared.notifications = self.whole_file(file, root);
        self.refuse_secrets(file, "", root);
        let mut config = Notifications::default();
        let Some(entries) = root.entries() else {
            let hint = "Write `recipients:` and `policies:` with their entries indented below.";
            self.report(diag::NOTIFICATIONS, file, "", root.span, "the notification configuration must be a mapping", hint);
            return;
        };
        let mut references = Vec::new();
        for e in entries.iter().filter(|e| e.key != SECRET_FIELD) {
            match e.key.as_str() {
                "recipients" => self.recipients(file, e, &mut config),
                "policies" => self.policies(file, e, &mut config, &mut references),
                "liveness" => self.liveness(file, e, &mut config, &mut references),
                "link" => match e.value.as_str().filter(|url| https_url(url)) {
                    Some(url) => config.link = Some(url.to_string()),
                    None => {
                        let hint = "Write the https:// address of this site's UI, or leave `link` out to send no URL.";
                        self.report(diag::NOTIFICATIONS, file, "link", e.value.span, "link must be an https:// URL", hint);
                    }
                },
                other => {
                    let hint = "Known fields: recipients, policies, liveness, link.";
                    self.report(diag::NOTIFICATIONS, file, other, e.key_span, &format!("unknown field '{other}'"), hint);
                }
            }
        }
        let declared: BTreeSet<&str> =
            root.get("recipients").and_then(Node::entries).unwrap_or_default().iter().map(|r| r.key.as_str()).collect();
        for Reference { path, span, name } in references {
            if !declared.contains(name.as_str()) {
                let hint = "Define the recipient under `recipients:`, or correct the name.";
                self.report(diag::NOTIFICATIONS, file, &path, span, &format!("no recipient named '{name}'"), hint);
            }
        }
        self.project.notifications = Some(config);
    }

    fn refuse_secrets(&mut self, file: &str, path: &str, node: &Node) {
        let join = |key: &str| if path.is_empty() { key.to_string() } else { format!("{path}.{key}") };
        match &node.kind {
            yaml::Kind::Map(entries) => {
                for e in entries {
                    if e.key == SECRET_FIELD {
                        let hint = "Secrets never go in configuration: set the bot token in the IRON_TELEGRAM_TOKEN environment variable.";
                        let message = "a token in configuration would be published with the repository";
                        self.report(diag::SECRET_IN_CONFIG, file, &join(&e.key), e.key_span, message, hint);
                    } else {
                        self.refuse_secrets(file, &join(&e.key), &e.value);
                    }
                }
            }
            yaml::Kind::Seq(items) => {
                for (i, item) in items.iter().enumerate() {
                    self.refuse_secrets(file, &format!("{path}[{i}]"), item);
                }
            }
            yaml::Kind::Scalar { .. } => {}
        }
    }

    fn recipients(&mut self, file: &str, e: &Entry, config: &mut Notifications) {
        let Some(recipients) = e.value.entries() else {
            let hint = "Indent each recipient below `recipients:`, such as `shift_operator: { telegram: 123456789 }`.";
            self.report(diag::NOTIFICATIONS, file, "recipients", e.key_span, "recipients must be a mapping", hint);
            return;
        };
        for r in recipients.iter().filter(|r| r.key != SECRET_FIELD) {
            let path = format!("recipients.{}", r.key);
            if !is_path_segment(&r.key) {
                let hint = "A recipient name is a lowercase letter followed by lowercase letters, digits, or '_'.";
                self.report(diag::NOTIFICATIONS, file, &path, r.key_span, "not a recipient name", hint);
                continue;
            }
            let addresses: Vec<&Entry> = r.value.entries().unwrap_or_default().iter().filter(|a| a.key != SECRET_FIELD).collect();
            let [address] = addresses.as_slice() else {
                let hint = "Give exactly one address, such as `telegram: 123456789`.";
                self.report(diag::NOTIFICATIONS, file, &path, r.key_span, "a recipient has exactly one address", hint);
                continue;
            };
            if address.key != "telegram" {
                let at = format!("{path}.{}", address.key);
                let message = format!("unknown channel '{}'", address.key);
                self.report(diag::NOTIFICATIONS, file, &at, address.key_span, &message, "Known channels: telegram.");
                continue;
            }
            match address.value.as_str().filter(|chat| telegram_chat(chat)) {
                Some(chat) => {
                    config.recipients.insert(r.key.clone(), Recipient { channel: "telegram".into(), address: chat.to_string() });
                }
                None => {
                    let hint = "A Telegram chat id is an integer (negative for a group) or a channel's \"@username\" in quotes.";
                    let at = format!("{path}.telegram");
                    self.report(diag::NOTIFICATIONS, file, &at, address.value.span, "not a Telegram chat id", hint);
                }
            }
        }
    }

    fn recipient_list(&mut self, file: &str, path: &str, node: &Node, references: &mut Vec<Reference>) -> Vec<String> {
        let Some(items) = node.items() else {
            let hint = "Write the recipients as a list, such as `notify: [shift_operator]`.";
            self.report(diag::NOTIFICATIONS, file, path, node.span, "notify must be a list of recipient names", hint);
            return Vec::new();
        };
        let mut names = Vec::new();
        for item in items {
            match item.as_str() {
                Some(name) => {
                    references.push(Reference { path: path.to_string(), span: item.span, name: name.to_string() });
                    names.push(name.to_string());
                }
                None => self.report(diag::NOTIFICATIONS, file, path, item.span, "not a recipient name", "Write each recipient's name."),
            }
        }
        names
    }

    fn policies(&mut self, file: &str, e: &Entry, config: &mut Notifications, references: &mut Vec<Reference>) {
        let Some(policies) = e.value.entries() else {
            let hint = "Indent the policies below `policies:`, named critical, high, medium, or low.";
            self.report(diag::NOTIFICATIONS, file, "policies", e.key_span, "policies must be a mapping", hint);
            return;
        };
        for p in policies.iter().filter(|p| p.key != SECRET_FIELD) {
            let path = format!("policies.{}", p.key);
            let Some(priority) = Notifications::priority_of(&p.key) else {
                let hint = format!("A policy is named for the priority it applies to: {}.", POLICY_NAMES.join(", "));
                self.report(diag::NOTIFICATIONS, file, &path, p.key_span, &format!("unknown policy '{}'", p.key), &hint);
                continue;
            };
            let Some(items) = p.value.items().filter(|items| !items.is_empty()) else {
                let hint = "Write the steps as a list: `- notify: [shift_operator]`, then `- after: 5m` with its `notify`.";
                self.report(diag::NOTIFICATIONS, file, &path, p.key_span, "a policy is a non-empty list of steps", hint);
                continue;
            };
            let mut steps: Vec<Step> = Vec::new();
            for (i, item) in items.iter().enumerate() {
                if let Some(step) = self.step(file, &format!("{path}[{i}]"), item, steps.last(), references) {
                    steps.push(step);
                }
            }
            config.policies.insert(priority, steps);
        }
    }

    fn step(&mut self, file: &str, at: &str, item: &Node, previous: Option<&Step>, references: &mut Vec<Reference>) -> Option<Step> {
        let Some(fields) = item.entries() else {
            let hint = "A step has `notify:` and, unless it is at once, `after:`.";
            self.report(diag::NOTIFICATIONS, file, at, item.span, "a step must be a mapping", hint);
            return None;
        };
        for f in fields.iter().filter(|f| !["after", "notify", SECRET_FIELD].contains(&f.key.as_str())) {
            let message = format!("unknown field '{}'", f.key);
            self.report(diag::NOTIFICATIONS, file, &format!("{at}.{}", f.key), f.key_span, &message, "Known fields: after, notify.");
        }
        let after = match item.get("after") {
            None => Millis::ZERO,
            Some(n) => {
                let Some(after) = n.as_millis() else {
                    self.report(
                        diag::NOTIFICATIONS,
                        file,
                        &format!("{at}.after"),
                        n.span,
                        "not a duration",
                        "Write a duration such as 5m or 1h.",
                    );
                    return None;
                };
                after
            }
        };
        if let Some(previous) = previous.filter(|p| p.after >= after) {
            let hint = format!("Each step comes after the one before it, which is due after {} ms.", previous.after.as_ms());
            let span = item.get("after").map_or(item.span, |n| n.span);
            let message = "steps must be in strictly increasing order of `after`";
            self.report(diag::NOTIFICATIONS, file, &format!("{at}.after"), span, message, &hint);
            return None;
        }
        let Some(notify) = item.get("notify") else {
            let hint = "Name who is told at this step: `notify: [shift_operator]`.";
            self.report(diag::NOTIFICATIONS, file, at, item.span, "a step needs `notify`", hint);
            return None;
        };
        let notify = self.recipient_list(file, &format!("{at}.notify"), notify, references);
        Some(Step { after, notify })
    }

    fn liveness(&mut self, file: &str, e: &Entry, config: &mut Notifications, references: &mut Vec<Reference>) {
        let Some(fields) = e.value.entries() else {
            let hint = "Indent `every`, `notify`, and `ping_every` below `liveness:`.";
            self.report(diag::NOTIFICATIONS, file, "liveness", e.key_span, "liveness must be a mapping", hint);
            return;
        };
        let mut liveness = Liveness::default();
        for f in fields.iter().filter(|f| f.key != SECRET_FIELD) {
            let path = format!("liveness.{}", f.key);
            match f.key.as_str() {
                "every" | "ping_every" => match f.value.as_millis().filter(|span| span.is_positive()) {
                    Some(span) if f.key == "every" => liveness.every = span,
                    Some(span) => liveness.ping_every = span,
                    None => {
                        let hint = "Write a duration above zero, such as 24h or 5m.";
                        self.report(diag::NOTIFICATIONS, file, &path, f.value.span, "not a duration above zero", hint);
                    }
                },
                "notify" => liveness.notify = self.recipient_list(file, &path, &f.value, references),
                other => {
                    let hint = "Known fields: every, notify, ping_every.";
                    self.report(diag::NOTIFICATIONS, file, &path, f.key_span, &format!("unknown field '{other}'"), hint);
                }
            }
        }
        config.liveness = liveness;
    }

    fn expression(&mut self, file: &str, path: &str, node: &Node) -> Option<Expr> {
        let parsed = node.as_str().ok_or_else(|| "an expression must be text".to_string());
        match parsed.and_then(|text| expr::parse(text).map_err(|e| e.message)) {
            Ok(e) => Some(e),
            Err(message) => {
                let hint = "See docs/specs/expressions.md for the grammar and the list of functions.";
                self.report(diag::EXPR_SYNTAX, file, path, node.span, &message, hint);
                None
            }
        }
    }

    fn check_expressions(&mut self) {
        let mut found = Vec::new();
        for p in &self.pending {
            let tags = &self.project.tags;
            let checked = p.expr.check(&|name| tags.get(name).map(|t| t.ty.expr_type()));
            let (rule, message, hint): (Rule, String, &str) = match checked {
                Ok(t) if t == p.want => continue,
                Ok(_) => {
                    let want = if p.want == Type::Bool { "a boolean" } else { "a number" };
                    let hint = "Check the tag's `type` against what the expression computes.";
                    (diag::EXPR_TYPE, format!("the expression must produce {want}"), hint)
                }
                Err(e) => match e.kind {
                    ErrorKind::UnknownReference => {
                        (diag::EXPR_REFERENCE, e.message, "Reference a tag by its full path, for example zone_1.air_temperature.")
                    }
                    ErrorKind::IfBranches => {
                        (diag::EXPR_IF, e.message, "Both results of if(cond, a, b) must be numbers, or both booleans.")
                    }
                    _ => (diag::EXPR_TYPE, e.message, "Numbers and booleans do not mix: compare first, then combine."),
                },
            };
            found.push((rule, p.file.clone(), p.path.clone(), p.span, message, hint));
        }
        for (rule, file, path, span, message, hint) in found {
            self.report(rule, &file, &path, span, &message, hint);
        }
    }

    fn order_derived(&mut self) {
        let graph: BTreeMap<&str, (Vec<&str>, &Pending)> =
            self.pending.iter().filter_map(|p| Some((p.tag.as_deref()?, (p.expr.refs(), p)))).collect();
        let mut visits: BTreeMap<&str, Visit> = BTreeMap::new();
        let mut order = Vec::new();
        let mut cycles: BTreeMap<Vec<&str>, (&Pending, String)> = BTreeMap::new();
        for start in graph.keys().copied() {
            if visits.contains_key(start) {
                continue;
            }
            visits.insert(start, Visit::OnStack);
            let mut stack = vec![(start, 0)];
            while let Some((node, next)) = stack.pop() {
                let Some(dep) = graph[node].0.get(next).copied() else {
                    visits.insert(node, Visit::Done);
                    order.extend(TagPath::parse(node));
                    continue;
                };
                stack.push((node, next + 1));
                match visits.get(dep) {
                    Some(Visit::Done) => {}
                    Some(Visit::OnStack) => {
                        let at = stack.iter().position(|(n, _)| *n == dep).unwrap_or(0);
                        let mut members: Vec<&str> = stack[at..].iter().map(|(n, _)| *n).collect();
                        let first = members.iter().enumerate().min_by_key(|(_, n)| **n).map_or(0, |(i, _)| i);
                        members.rotate_left(first);
                        let chain = format!("{} → {}", members.join(" → "), members[0]);
                        let mut key = members.clone();
                        key.sort_unstable();
                        cycles.entry(key).or_insert((graph[members[0]].1, chain));
                    }
                    None if graph.contains_key(dep) => {
                        visits.insert(dep, Visit::OnStack);
                        stack.push((dep, 0));
                    }
                    None => {}
                }
            }
        }
        let found: Vec<_> = cycles.into_values().map(|(p, chain)| (p.file.clone(), p.path.clone(), p.span, chain)).collect();
        for (file, path, span, chain) in found {
            let hint = "Break the cycle: at least one of these tags must be computed from measured tags only.";
            self.report(diag::EXPR_CYCLE, &file, &path, span, &format!("derived tags depend on each other: {chain}"), hint);
        }
        self.project.derived_order = order;
    }

    fn check_modbus_connections(&mut self) {
        let mut found: Vec<(Rule, String, String, Span, String, String)> = Vec::new();
        let mut segments: BTreeMap<String, String> = BTreeMap::new();
        for u in &self.modbus {
            if let Some(max_block) = self.max_blocks.get(&u.host) {
                let Some(limit) = max_block.unwrap_or(Some(f64::from(MAX_REGISTERS))) else { continue };
                if let Some(width) = u.width.filter(|w| *w as f64 > limit) {
                    let message =
                        format!("this value needs {width} registers in one request, but connection `{}` has max_block {limit}", u.host);
                    let hint = format!("Raise max_block of `{}` to at least {width}; a value is never split across requests.", u.host);
                    found.push((diag::CONNECTION_BLOCK, u.file.clone(), u.path.clone(), u.span, message, hint));
                }
                continue;
            }
            let segment = Alias::of_host(&u.host).into_string();
            let clash = if self.max_blocks.contains_key(&segment) {
                Some(format!("alias `{segment}`"))
            } else {
                segments.get(&segment).filter(|other| **other != u.host).map(|other| format!("host `{other}`"))
            };
            segments.entry(segment.clone()).or_insert_with(|| u.host.clone());
            if let Some(clash) = clash {
                let message = format!("host `{}` is named `{segment}` in system tags, the same as {clash}", u.host);
                let hint = "Define an alias for this host in config/connections.yaml and use it in the source.".to_string();
                found.push((diag::HOST_SEGMENT, u.file.clone(), u.path.clone(), u.span, message, hint));
            }
        }
        for (rule, file, path, span, message, hint) in found {
            self.report(rule, &file, &path, span, &message, &hint);
        }
    }

    fn check_feedback(&mut self) {
        let mut found = Vec::new();
        for f in &self.feedback {
            match (self.project.tags.get(f.tag.as_str()), f.ty) {
                (None, _) => {
                    let hint = "Name an existing tag by its full path.";
                    found.push((diag::COMMAND, f.clone(), format!("feedback tag '{}' does not exist", f.tag), hint));
                }
                (Some(t), Some(ty)) if t.ty.expr_type() != ty.expr_type() => {
                    let kind = |t: TagType| if t == TagType::Bool { "a bool" } else { "a number" };
                    let message = format!("feedback tag '{}' reads {} but the command writes {}", f.tag, kind(t.ty), kind(ty));
                    found.push((diag::COMMAND_FEEDBACK, f.clone(), message, "Name the tag that reads back what this command sets."));
                }
                (Some(t), Some(ty)) if ty != TagType::Bool && (t.scaling.is_some() || (t.unit.is_some() && t.unit != f.unit)) => {
                    let message = if t.scaling.is_some() {
                        format!("feedback tag '{}' is scaled, but a command writes its value unscaled", f.tag)
                    } else {
                        format!(
                            "feedback tag '{}' reads {}, the command writes {}",
                            f.tag,
                            t.unit.as_deref().unwrap_or("-"),
                            f.unit.as_deref().unwrap_or("no unit")
                        )
                    };
                    let hint = "IRON never converts implicitly: give the command the feedback tag's unit, and a feedback tag without scaling that reads the value as the command writes it.";
                    found.push((diag::COMMAND_UNIT, f.clone(), message, hint));
                }
                _ => {}
            }
        }
        for (rule, f, message, hint) in found {
            self.report(rule, &f.file, &f.path, f.span, &message, hint);
        }
    }
}

fn command_defaults(def: &CommandDef, written: &dyn Fn(&str) -> bool) -> Vec<Setting> {
    let mut defaults = Vec::new();
    let mut default = |field: &'static str, value: String| {
        if !written(field) {
            defaults.push(Setting { field: Field::Direct(field), value: Value::Raw(value) });
        }
    };
    default("requires_role", DEFAULT_REQUIRES_ROLE.name().to_string());
    default("requires_confirm", DEFAULT_REQUIRES_CONFIRM.to_string());
    if def.awaits_feedback() {
        default("feedback_timeout", DEFAULT_FEEDBACK_TIMEOUT.text());
        if def.ty != TagType::Bool {
            default("feedback_tolerance", def.tolerance().to_string());
        }
    }
    defaults
}

const SECRET_FIELD: &str = "token";

struct Reference {
    path: String,
    span: Span,
    name: String,
}

fn https_url(text: &str) -> bool {
    text.strip_prefix("https://").is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn telegram_chat(text: &str) -> bool {
    match text.strip_prefix('@') {
        Some(name) => !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => {
            let digits = text.strip_prefix('-').unwrap_or(text);
            (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0')
        }
    }
}
