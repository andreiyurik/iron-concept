use super::{FeedbackRef, Validator, Wait};
use crate::diag;
use crate::model::{
    Command, Field, Setting, Source, COMMAND_TTL, DEFAULT_FEEDBACK_TIMEOUT, DEFAULT_REQUIRES_CONFIRM, DEFAULT_REQUIRES_ROLE,
};
use crate::protocol::{Access, Address};
use crate::schema::COMMAND_FIELDS;
use crate::yaml::{Node, Value};
use iron_domain::auth::Role;
use iron_domain::command::{hold_value, CommandDef, RESULT_RETENTION};
use iron_domain::path::{CommandPath, TagPath};
use iron_domain::time::Millis;
use iron_domain::{TagType, Value as DomainValue};

impl Validator<'_> {
    pub(super) fn command_file(&mut self, file: &str, root: &Node) {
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
                    Some(t) => self.source(file, &at("target"), t, ty, Access::Write),
                    None => {
                        let hint = "Add `target:` with the writable address.";
                        self.report(diag::COMMAND, file, &path, cmd.key_span, "a command needs `target`", hint);
                        None
                    }
                };
                if target.as_ref().is_some_and(Address::needs_feedback) && get("feedback_tag").is_none() {
                    let message = "nothing would tell whether this command arrived: a broker only passes it on";
                    let hint =
                        "Add `feedback_tag:` naming a tag that reads the state the device reports back, or a sensor that sees the effect.";
                    self.report(diag::MQTT_FEEDBACK, file, &path, cmd.key_span, message, hint);
                }
                if let Some(r) = get("requires_role") {
                    match r.as_str().and_then(Role::parse) {
                        None => self.report(
                            diag::COMMAND,
                            file,
                            &at("requires_role"),
                            r.span,
                            "unknown role",
                            "Use operator, engineer, or admin.",
                        ),
                        Some(Role::Viewer) => {
                            let hint = "A viewer never writes; use operator, engineer, or admin.";
                            self.report(
                                diag::COMMAND_ROLE,
                                file,
                                &at("requires_role"),
                                r.span,
                                "a command cannot require only the viewer role",
                                hint,
                            );
                        }
                        Some(_) => {}
                    }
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
                    let target = target.clone();
                    self.feedback.push(FeedbackRef { file: file.into(), path: at("feedback_tag"), span: f.span, tag, ty, unit, target });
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
                if let Some(max_step) = get("max_step") {
                    self.max_step_spans.insert(path.clone(), max_step.span);
                }
                let rules = get("rules").map(|r| self.rules(file, &path, r, def.as_ref())).unwrap_or_default();
                let protection = text("protection").filter(|p| !p.trim().is_empty());
                if let (Some(r), None) = (get("rules"), &protection) {
                    let message = "a command driven by rules declares no `protection`";
                    let hint = "Add `protection:` naming the hardware that stops the equipment when a write is wrong — end-stops, a thermal relay, a float switch.";
                    self.report(diag::NO_PROTECTION, file, &at("rules"), r.span, message, hint);
                }
                let defaults = def.as_ref().map(|d| command_defaults(d, &|key| get(key).is_some())).unwrap_or_default();
                let declaration = self.declaration(file, cmd, defaults, Vec::new());
                let Ok(command_path) = CommandPath::parse(&path) else { continue };
                if let Some(declaration) = declaration {
                    self.project.declared.commands.insert(command_path.clone(), declaration);
                }
                let (Some(def), Some(target)) = (def, target.map(Source::Device)) else { continue };
                if let Some(target) = get("target").map(|n| n.span) {
                    let feedback_timeout = get("feedback_timeout").map(|n| n.span);
                    self.waits.push(Wait { file: file.into(), command: command_path.clone(), target, feedback_timeout });
                }
                let command = Command { def, target, unit: text("unit"), description: text("description"), protection, rules };
                self.project.commands.insert(command_path, command);
            }
        }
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

    pub(super) fn check_waits(&mut self) {
        for Wait { file, command: path, target, feedback_timeout } in std::mem::take(&mut self.waits) {
            let Some(command) = self.project.commands.get(&path) else { continue };
            let window = command.def.window(self.project.grace_of(command));
            if window <= RESULT_RETENTION {
                continue;
            }
            let kept = RESULT_RETENTION.text();
            let without_feedback =
                window.saturating_sub(if command.def.awaits_feedback() { command.def.feedback_timeout } else { Millis::ZERO });
            let longest = Millis::from_secs(RESULT_RETENTION.saturating_sub(without_feedback).as_ms().div_euclid(1000));
            let (field, span, message, hint) = match feedback_timeout.filter(|_| longest.is_positive() && command.def.awaits_feedback()) {
                Some(span) => (
                    "feedback_timeout",
                    span,
                    format!(
                        "`feedback_timeout` {} is too long: a command's outcome is awaited for {kept} in all",
                        command.def.feedback_timeout.text()
                    ),
                    format!(
                        "Write at most {}. For a slower process, name a feedback_tag that shows sooner that the command was taken.",
                        longest.text()
                    ),
                ),
                None => (
                    "target",
                    target,
                    format!(
                        "a write over this connection may take {}, longer than the {kept} a command's outcome is awaited",
                        window.text()
                    ),
                    "Lower `timeout` or `retries` of the connection in config/connections.yaml.".to_string(),
                ),
            };
            self.report(diag::COMMAND_FEEDBACK, &file, &format!("{path}.{field}"), span, &message, &hint);
        }
    }

    pub(super) fn check_feedback(&mut self) {
        let mut found = Vec::new();
        for f in &self.feedback {
            let read = self.project.addresses_behind(&f.tag);
            if let Some(p) = f.target.as_ref().and_then(|target| read.iter().find_map(|address| target.unconfirmed_by(address))) {
                found.push((p.rule, f.clone(), p.message, p.hint));
            }
            let command = f.path.strip_suffix(".feedback_tag").and_then(|path| CommandPath::parse(path).ok());
            let timeout = command.and_then(|path| self.project.commands.get(&path)).map(|c| c.def.feedback_timeout);
            let inputs = self.project.device_tags_behind(&f.tag).into_iter().filter(|(_, _, address)| !address.sends_on_its_own());
            let slowest = inputs.filter_map(|(path, tag, _)| Some((tag.scan_rate?, path))).max();
            if let (Some(timeout), Some((scan_rate, slowest))) = (timeout.filter(|t| t.is_positive()), slowest) {
                if scan_rate >= timeout {
                    let message = format!(
                        "'{slowest}' is read every {}, but the command waits only {} for it, so a write that worked may be reported as failed",
                        scan_rate.text(),
                        timeout.text()
                    );
                    let hint = format!("Lower scan_rate of '{slowest}', or make feedback_timeout longer than it.");
                    found.push((diag::FEEDBACK_TOO_RARE, f.clone(), message, hint));
                }
            }
            match (self.project.tags.get(f.tag.as_str()), f.ty) {
                (None, _) => {
                    let hint = "Name an existing tag by its full path.";
                    found.push((diag::COMMAND, f.clone(), format!("feedback tag '{}' does not exist", f.tag), hint.to_string()));
                }
                (Some(t), Some(ty)) if t.ty.expr_type() != ty.expr_type() => {
                    let kind = |t: TagType| if t == TagType::Bool { "a bool" } else { "a number" };
                    let message = format!("feedback tag '{}' reads {} but the command writes {}", f.tag, kind(t.ty), kind(ty));
                    found.push((
                        diag::COMMAND_FEEDBACK,
                        f.clone(),
                        message,
                        "Name the tag that reads back what this command sets.".to_string(),
                    ));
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
                    found.push((diag::COMMAND_UNIT, f.clone(), message, hint.to_string()));
                }
                _ => {}
            }
        }
        for (rule, f, message, hint) in found {
            self.report(rule, &f.file, &f.path, f.span, &message, &hint);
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
