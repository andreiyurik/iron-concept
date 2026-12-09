use super::{Alarms, Pending, Validator};
use crate::diag;
use crate::model::{AlarmInfo, Field, Setting, DEFAULT_ADJUSTABLE, DEFAULT_ALARM_DEADBAND, DEFAULT_OFF_DELAY, DEFAULT_ON_DELAY};
use crate::schema::ALARM_FIELDS;
use crate::yaml::{Node, Value};
use iron_domain::alarm::{AlarmDef, Condition, NamedAlarm, LEVELS};
use iron_domain::expr::Type;
use iron_domain::TagType;
use std::collections::BTreeMap;

impl Validator<'_> {
    pub(super) fn alarms(&mut self, file: &str, tag: &str, node: &Node, ty: Option<TagType>, range: Option<(f64, f64)>) -> Alarms {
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
}
