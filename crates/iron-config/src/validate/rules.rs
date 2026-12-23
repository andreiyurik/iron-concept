use super::rule_reach::RuleWrite;
use super::{Pending, Validator};
use crate::diag;
use crate::schema::RULE_FIELDS;
use crate::yaml::{Entry, Node};
use iron_domain::command::{check_value, CommandDef};
use iron_domain::expr::Type;
use iron_domain::path::TagPath;
use iron_domain::rule::{Condition, NamedRule, RuleDef, Trigger, DEFAULT_DELAY, ROLE};
use iron_domain::schedule::{At, Days, TimeOfDay, Window};
use iron_domain::Value;

const SCHEDULE_TIMES: [&str; 3] = ["at", "from", "to"];
const CONDITION_KEYS: [&str; 4] = ["when", "until", "on_delay", "off_delay"];

impl Validator<'_> {
    pub(super) fn rules(&mut self, file: &str, command: &str, node: &Node, def: Option<&CommandDef>) -> Vec<NamedRule> {
        let base = format!("{command}.rules");
        let Some(entries) = node.entries() else {
            let hint = "Write `rules:` followed by named rules, each with `when:` and `value:`.";
            self.report(diag::RULE, file, &base, node.span, "`rules` must be a mapping", hint);
            return Vec::new();
        };
        if let Some(def) = def.filter(|d| d.requires_confirm || !ROLE.permits(d.requires_role)) {
            let message = if def.requires_confirm {
                "a rule cannot drive a command that requires confirmation".to_string()
            } else {
                format!("a rule acts as {} and cannot drive a command that requires {}", ROLE.name(), def.requires_role.name())
            };
            let hint = "This command was declared for a person. Remove the rules, or set requires_confirm: false and requires_role: operator if it is safe to automate.";
            self.report(diag::RULE_AUTHORITY, file, &base, node.span, &message, hint);
        }
        entries.iter().filter_map(|rule| self.rule(file, command, rule, def)).collect()
    }

    fn rule(&mut self, file: &str, command: &str, rule: &Entry, def: Option<&CommandDef>) -> Option<NamedRule> {
        let base = format!("{command}.rules");
        let path = format!("{base}.{}", rule.key);
        let fields = self.section(file, &path, rule, "a rule");
        if fields.is_empty() {
            return None;
        }
        if rule.key.contains('.') || TagPath::parse(&format!("{base}.{}", rule.key)).is_err() {
            let hint = "Name a rule with letters, digits, and underscores, such as zone_1_hot.";
            self.report(diag::RULE, file, &path, rule.key_span, "not a valid rule name", hint);
            return None;
        }
        self.fields(file, &path, fields, &RULE_FIELDS, None);
        self.durations(file, &path, &rule.value, &["on_delay", "off_delay"]);
        let get = |name: &str| rule.value.get(name);
        let trigger = self.trigger(file, &path, rule);
        let value = match get("value") {
            Some(node) => self.literal(file, &format!("{path}.value"), node, def),
            None => {
                let hint = "Add `value:` — what the rule sends when it becomes active.";
                self.report(diag::RULE, file, &path, rule.key_span, "a rule needs `value`", hint);
                None
            }
        };
        let release = get("release").and_then(|node| self.literal(file, &format!("{path}.release"), node, def));
        for (field, literal) in [("value", value), ("release", release)] {
            if let (Some(node), Some(Value::Number(value))) = (get(field), literal) {
                let write = RuleWrite { file: file.into(), path: format!("{path}.{field}"), span: node.span, value };
                self.rule_writes.entry(command.to_string()).or_default().push(write);
            }
        }
        let delay = |name: &str| get(name).and_then(Node::as_millis).unwrap_or(DEFAULT_DELAY);
        let def = RuleDef { trigger: trigger?, on_delay: delay("on_delay"), off_delay: delay("off_delay"), value: value?, release };
        Some(NamedRule { name: rule.key.clone(), def })
    }

    fn trigger(&mut self, file: &str, path: &str, rule: &Entry) -> Option<Trigger> {
        let get = |name: &str| rule.value.get(name);
        if SCHEDULE_TIMES.iter().any(|key| get(key).is_some()) {
            return self.schedule(file, path, rule);
        }
        if let Some(days) = get("days") {
            let hint = "`days` only applies to a schedule: add `at`, or `from` and `to`, or remove `days`.";
            self.report(diag::RULE_SCHEDULE, file, &format!("{path}.days"), days.span, "`days` without a schedule time", hint);
            return None;
        }
        let Some(when) = get("when") else {
            let hint = "Add `when:` — a bool expression over tags, such as \"zone_1.air_temperature > 28\" — or a schedule: `at: \"02:00\"`, or `from: \"06:00\"` and `to: \"20:00\"`.";
            self.report(diag::RULE, file, path, rule.key_span, "a rule needs `when` or a schedule", hint);
            return None;
        };
        let when = self.condition(file, &format!("{path}.when"), when);
        let until = get("until").and_then(|node| self.condition(file, &format!("{path}.until"), node));
        Some(Trigger::Condition { when: when?, until })
    }

    fn schedule(&mut self, file: &str, path: &str, rule: &Entry) -> Option<Trigger> {
        let get = |name: &str| rule.value.get(name);
        if let Some((key, node)) = CONDITION_KEYS.iter().find_map(|key| get(key).map(|node| (key, node))) {
            let hint = "A rule is a condition (`when`) or a schedule (`at`, or `from` and `to`), not both; make it two rules.";
            self.report(
                diag::RULE_SCHEDULE,
                file,
                &format!("{path}.{key}"),
                node.span,
                &format!("`{key}` does not apply to a schedule"),
                hint,
            );
            return None;
        }
        let days = match get("days") {
            Some(node) => self.schedule_part(
                file,
                &format!("{path}.days"),
                node,
                Days::parse,
                "Give days such as mon-fri or sat,sun, without quotes in the value.",
            ),
            None => Some(Days::EVERY),
        };
        let time_hint = "Give a local time such as 05:30, without quotes in the value, from 00:00 to 23:59; `to` may also be 24:00.";
        match (get("at"), get("from"), get("to")) {
            (Some(at), None, None) => {
                if let Some(release) = get("release") {
                    let hint = "An `at` sends `value` once; use a window (`from` and `to`) to send `release` when it closes.";
                    self.report(
                        diag::RULE_SCHEDULE,
                        file,
                        &format!("{path}.release"),
                        release.span,
                        "`release` does not apply to an `at`",
                        hint,
                    );
                    return None;
                }
                let at = self.schedule_part(file, &format!("{path}.at"), at, TimeOfDay::parse, time_hint);
                Some(Trigger::At(At { at: at?, days: days? }))
            }
            (None, Some(from_node), Some(to_node)) => {
                let from = self.schedule_part(file, &format!("{path}.from"), from_node, TimeOfDay::parse, time_hint);
                let to = self.schedule_part(file, &format!("{path}.to"), to_node, TimeOfDay::parse_end, time_hint);
                if from.is_some() && from == to {
                    let hint = "Give the window a length; for the whole day give 00:00 as `from` and 24:00 as `to`.";
                    self.report(diag::RULE_SCHEDULE, file, &format!("{path}.to"), to_node.span, "`to` equals `from`", hint);
                    return None;
                }
                Some(Trigger::Window(Window { from: from?, to: to?, days: days? }))
            }
            _ => {
                let hint = "Give `at`, such as 02:00, for one moment, or `from` and `to`, such as 06:00 and 20:00, for a window.";
                self.report(diag::RULE_SCHEDULE, file, path, rule.key_span, "a schedule is `at`, or `from` and `to`", hint);
                None
            }
        }
    }

    fn schedule_part<T>(&mut self, file: &str, path: &str, node: &Node, parse: fn(&str) -> Option<T>, hint: &str) -> Option<T> {
        let parsed = node.as_str().and_then(parse);
        if parsed.is_none() {
            let field = path.rsplit('.').next().unwrap_or(path);
            self.report(diag::RULE_SCHEDULE, file, path, node.span, &format!("not a valid `{field}`"), hint);
        }
        parsed
    }

    fn condition(&mut self, file: &str, path: &str, node: &Node) -> Option<Condition> {
        let expr = self.expression(file, path, node)?;
        self.pending.push(Pending {
            file: file.into(),
            path: path.into(),
            span: node.span,
            expr: expr.clone(),
            want: Type::Bool,
            tag: None,
        });
        Some(Condition { text: node.as_str()?.to_string(), expr })
    }

    fn literal(&mut self, file: &str, path: &str, node: &Node, def: Option<&CommandDef>) -> Option<Value> {
        let given = node.as_bool().map(Value::Bool).or_else(|| node.as_f64().map(Value::Number));
        let checked = match (given, def) {
            (None, _) => Err("not a number or true/false".to_string()),
            (Some(value), Some(def)) => {
                check_value(def, value).map_err(|refusal| format!("the command would refuse this value: {refusal}"))
            }
            (Some(value), None) => Ok(value),
        };
        match checked {
            Ok(value) => Some(value),
            Err(message) => {
                let hint = "Give a literal of the command's type, inside its `limits`.";
                self.report(diag::RULE, file, path, node.span, &message, hint);
                None
            }
        }
    }
}
