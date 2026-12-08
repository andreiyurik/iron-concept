use crate::diag::{self, Diagnostic, Location, Report, Rule};
use crate::model::{AlarmInfo, Connection, Project, Source, Tag, DEFAULT_SCAN_RATE_MS};
use crate::yaml::{self, Entry, Node, Span};
use iron_domain::alarm::{AlarmDef, Condition, LEVELS};
use iron_domain::decode::ByteOrder;
use iron_domain::expr::{self, ErrorKind, Expr, Type};
use iron_domain::history::{Keep, Retention};
use iron_domain::scaling::Scaling;
use iron_domain::sim::{parse_sim, GRAMMAR as SIM_GRAMMAR};
use iron_domain::source::{host_segment, parse_modbus, SourceError, Table};
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet};

pub type Files = BTreeMap<String, String>;

fn is_segment(name: &str) -> bool {
    iron_domain::is_path_segment(name)
}

const SCHEMES: [&str; 10] = ["modbus", "modbus+rtu", "opcua", "s7", "mqtt", "i2c", "gpio", "1wire", "spi", "sim"];
const TAG_FIELDS: [&str; 11] =
    ["source", "derived", "type", "unit", "description", "scan_rate", "deadband", "range", "scaling", "signal", "alarms"];
const ALARM_FIELDS: [&str; 12] = [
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
];
const COMMAND_FIELDS: [&str; 11] = [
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
];
const CONNECTION_FIELDS: [&str; 10] =
    ["host", "port", "unit", "order", "timeout", "retries", "max_block", "max_gap", "concurrency", "serial"];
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
    feedback: Vec<(String, String, Span, String)>,
    commands: BTreeSet<String>,
    max_blocks: BTreeMap<String, Option<Option<f64>>>,
    modbus: Vec<ModbusUse>,
}

struct ModbusUse {
    file: String,
    path: String,
    span: Span,
    host: String,
    width: Option<usize>,
}

type Alarms = (Vec<(String, AlarmDef)>, BTreeMap<String, AlarmInfo>);

pub struct Checked {
    pub report: Report,
    pub project: Project,
}

#[must_use]
pub fn validate(files: &Files) -> Report {
    check(files).report
}

#[must_use]
pub fn check<'a>(files: &'a Files) -> Checked {
    let mut v = Validator {
        files,
        diags: Vec::new(),
        project: Project::default(),
        pending: Vec::new(),
        feedback: Vec::new(),
        commands: BTreeSet::new(),
        max_blocks: BTreeMap::new(),
        modbus: Vec::new(),
    };
    for (file, src) in files.iter().filter(|(f, _)| f.ends_with(".yaml") || f.ends_with(".yml")) {
        let handler: fn(&mut Validator<'a>, &str, &Node) = match file.as_str() {
            f if f.starts_with("config/tags/") => Validator::tag_file,
            f if f.starts_with("config/commands/") => Validator::command_file,
            "config/connections.yaml" => Validator::connections,
            "config/historian.yaml" => Validator::historian,
            f if f.starts_with("config/") => {
                let hint = "The current build checks tags, commands, connections, and the historian only.";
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

impl Validator<'_> {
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
                _ => {}
            }
        }
    }

    fn durations(&mut self, file: &str, base: &str, node: &Node, keys: &[&str]) {
        for key in keys {
            if let Some(n) = node.get(key).filter(|n| n.as_ms().is_none()) {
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
        let (alarms, alarm_info) = node.get("alarms").map_or_else(Alarms::default, |a| self.alarms(file, path, a, ty, range));
        if let Some(ty) = ty {
            let source = node.get("source").and_then(Node::as_str).map(|uri| {
                parse_modbus(uri)
                    .map(Source::Modbus)
                    .or_else(|_| parse_sim(uri).map(Source::Sim))
                    .unwrap_or_else(|_| Source::Unsupported(uri.to_string()))
            });
            let scan_rate_ms = node.get("scan_rate").and_then(Node::as_ms).unwrap_or(DEFAULT_SCAN_RATE_MS);
            let deadband = node.get("deadband").and_then(Node::as_f64).unwrap_or(0.0);
            let text = |key: &str| node.get(key).and_then(Node::as_str).map(str::to_string);
            let (unit, description) = (text("unit"), text("description"));
            let tag = Tag { ty, unit, description, source, derived, scan_rate_ms, deadband, range, scaling, alarms, alarm_info };
            self.project.tags.insert(path.into(), tag);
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
        match parse_sim(node.as_str().unwrap_or_default()) {
            Ok(generator) => {
                if !ty.is_some_and(|t| t.expr_type() != generator.kind()) {
                    return;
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
            }
            Err(SourceError::Syntax(message)) => {
                self.report(diag::SIM_SOURCE, file, path, node.span, &message, &format!("Expected {SIM_GRAMMAR}."));
            }
            Err(SourceError::Scheme | SourceError::DatasheetNotation { .. }) => {}
        }
    }

    fn alarms(&mut self, file: &str, tag: &str, node: &Node, ty: Option<TagType>, range: Option<(f64, f64)>) -> Alarms {
        let base = format!("{tag}.alarms");
        let is_bool = ty == Some(TagType::Bool);
        let mut defs = Vec::new();
        let mut infos = BTreeMap::new();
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
            return (defs, infos);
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
            let priority = get("priority").and_then(Node::as_f64).filter(|p| p.fract() == 0.0 && (1.0..=4.0).contains(p));
            if let (Some(_), Some(priority)) = (&condition, priority) {
                let info = AlarmInfo {
                    priority: priority as u8,
                    message: text("message").unwrap_or_default(),
                    suppressed_when,
                    cause: text("cause"),
                    consequence: text("consequence"),
                    operator_action: text("operator_action"),
                };
                infos.insert(a.key.clone(), info);
            }
            if let Some(condition) = condition {
                let ms = |key: &str| get(key).and_then(Node::as_ms).unwrap_or(0);
                let deadband = get("deadband").and_then(Node::as_f64).unwrap_or(0.0);
                let def = AlarmDef { condition, deadband, on_delay_ms: ms("on_delay"), off_delay_ms: ms("off_delay") };
                defs.push((a.key.clone(), def));
            }
        }
        let ordered: Vec<f64> = limits.into_values().collect();
        if ordered.windows(2).any(|w| w[0] >= w[1]) {
            let hint = "Limits MUST satisfy low_low < low < high < high_high.";
            self.report(diag::ALARM_ORDER, file, &base, node.span, "alarm limits are out of order", hint);
        }
        (defs, infos)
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
                match get("target") {
                    Some(t) => self.source(file, &at("target"), t, ty, true),
                    None => {
                        let hint = "Add `target:` with the writable address.";
                        self.report(diag::COMMAND, file, &path, cmd.key_span, "a command needs `target`", hint);
                    }
                }
                if let Some(r) = get("requires_role").filter(|r| !r.as_str().is_some_and(|s| ROLES.contains(&s))) {
                    let hint = "Use viewer, operator, engineer, or admin.";
                    self.report(diag::COMMAND, file, &at("requires_role"), r.span, "unknown role", hint);
                }
                if let Some(c) = get("requires_confirm").filter(|c| c.as_bool().is_none()) {
                    let message = "`requires_confirm` must be true or false";
                    self.report(diag::COMMAND, file, &at("requires_confirm"), c.span, message, "Write true or false.");
                }
                self.durations(file, &path, &cmd.value, &["cooldown", "feedback_timeout"]);
                if let Some(l) = get("limits") {
                    self.pair(file, &at("limits"), l, true);
                }
                self.numbers(diag::COMMAND, file, &path, &cmd.value, &["max_step"], (f64::MIN_POSITIVE, f64::INFINITY), false);
                if let Some(f) = get("feedback_tag") {
                    self.feedback.push((file.into(), at("feedback_tag"), f.span, f.as_str().unwrap_or_default().into()));
                }
            }
        }
    }

    fn connections(&mut self, file: &str, root: &Node) {
        const WHOLE: [(&str, (f64, f64)); 6] = [
            ("port", (1.0, 65_535.0)),
            ("unit", (0.0, 255.0)),
            ("retries", (0.0, 100.0)),
            ("max_block", (1.0, 125.0)),
            ("max_gap", (0.0, 125.0)),
            ("concurrency", (1.0, 64.0)),
        ];
        for c in root.entries().unwrap_or_default() {
            if !is_segment(&c.key) {
                let message = format!("connection alias `{}` is not a path segment", c.key);
                let hint = format!("Use lowercase letters, digits, and `_`, starting with a letter, such as `{}`.", host_segment(&c.key));
                self.report(diag::ALIAS_NAME, file, &c.key, c.key_span, &message, &hint);
            }
            let fields = self.section(file, &c.key, c, "a connection");
            self.fields(file, &c.key, fields, &CONNECTION_FIELDS, None);
            if let Some(o) = c.value.get("order").filter(|o| o.as_str().and_then(ByteOrder::parse).is_none()) {
                let hint = format!("Use {}.", ByteOrder::NAMES);
                self.report(diag::CONNECTION, file, &format!("{}.order", c.key), o.span, "unknown byte order", &hint);
            }
            self.durations(file, &c.key, &c.value, &["timeout"]);
            if c.value.get("timeout").and_then(Node::as_ms) == Some(0) {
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
            let max_block = c.value.get("max_block").map(|m| m.as_f64().filter(|n| (1.0..=125.0).contains(n)));
            self.max_blocks.insert(c.key.clone(), max_block);
            let host = c.value.get("host").and_then(Node::as_str).unwrap_or(&c.key);
            let defaults = Connection::literal(host);
            let whole = |key: &str| c.value.get(key).and_then(Node::as_f64).filter(|n| n.fract() == 0.0 && *n >= 0.0);
            let connection = Connection {
                port: whole("port").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.port),
                unit: whole("unit").and_then(|n| u8::try_from(n as u64).ok()).unwrap_or(defaults.unit),
                order: c.value.get("order").and_then(Node::as_str).and_then(ByteOrder::parse).unwrap_or(defaults.order),
                timeout_ms: c.value.get("timeout").and_then(Node::as_ms).unwrap_or(defaults.timeout_ms),
                retries: whole("retries").and_then(|n| u32::try_from(n as u64).ok()).unwrap_or(defaults.retries),
                max_block: whole("max_block").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_block),
                max_gap: whole("max_gap").and_then(|n| u16::try_from(n as u64).ok()).unwrap_or(defaults.max_gap),
                ..defaults
            };
            self.project.connections.insert(c.key.clone(), connection);
            for (key, range) in WHOLE {
                self.numbers(diag::CONNECTION, file, &c.key, &c.value, &[key], range, true);
            }
        }
    }

    fn historian(&mut self, file: &str, root: &Node) {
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
                    Some(Keep::For(0)) => {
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
                    order.push(node.to_string());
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
                let Some(limit) = max_block.unwrap_or(Some(125.0)) else { continue };
                if let Some(width) = u.width.filter(|w| *w as f64 > limit) {
                    let message =
                        format!("this value needs {width} registers in one request, but connection `{}` has max_block {limit}", u.host);
                    let hint = format!("Raise max_block of `{}` to at least {width}; a value is never split across requests.", u.host);
                    found.push((diag::CONNECTION_BLOCK, u.file.clone(), u.path.clone(), u.span, message, hint));
                }
                continue;
            }
            let segment = host_segment(&u.host);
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
        let missing: Vec<_> = self.feedback.iter().filter(|(.., tag)| !self.project.tags.contains_key(tag)).cloned().collect();
        for (file, path, span, tag) in missing {
            let hint = "Name an existing tag by its full path.";
            self.report(diag::COMMAND, &file, &path, span, &format!("feedback tag '{tag}' does not exist"), hint);
        }
    }
}
