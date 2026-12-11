use super::{Alarms, Pending, Validator};
use crate::diag;
use crate::model::{Field, Setting, Source, Tag, BOOL_DEADBAND, DEFAULT_DEADBAND, DEFAULT_SCAN_RATE};
use crate::schema::TAG_FIELDS;
use crate::yaml::{Entry, Node, Value};
use iron_domain::expr::Type;
use iron_domain::path::TagPath;
use iron_domain::scaling::Scaling;
use iron_domain::sim::{parse_sim, Generator, GRAMMAR as SIM_GRAMMAR};
use iron_domain::source::{parse_modbus, SourceError};
use iron_domain::time::Millis;
use iron_domain::TagType;

impl Validator<'_> {
    pub(super) fn tag_file(&mut self, file: &str, root: &Node) {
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
                if let Some(rate) = node.get("scan_rate").filter(|r| r.as_millis() == Some(Millis::ZERO)) {
                    let hint =
                        "A device is polled every `scan_rate`; write a positive interval such as 1s, or remove the field for the default.";
                    self.report(diag::ZERO_SCAN_RATE, file, &at("scan_rate"), rate.span, "`scan_rate` must be greater than zero", hint);
                }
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
            self.note_process(file, path, node, &tag_path, &tag);
            if let Some(declaration) = self.declaration(file, entry, defaults, overrides) {
                self.project.declared.tags.insert(tag_path.clone(), declaration);
            }
            self.project.tags.insert(tag_path, tag);
        }
    }

    pub(super) fn sim_source(&mut self, file: &str, path: &str, node: &Node, ty: Option<TagType>) {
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
                let Some(kind) = generator.kind().filter(|k| ty.is_some_and(|t| t.expr_type() != *k)) else {
                    return true;
                };
                let (message, hint) = match kind {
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
}
