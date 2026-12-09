use super::{Pending, Validator};
use crate::diag;
use crate::schema::RULE_FIELDS;
use crate::yaml::{Entry, Node};
use iron_domain::command::{check_value, CommandDef};
use iron_domain::expr::Type;
use iron_domain::path::TagPath;
use iron_domain::rule::{Condition, NamedRule, RuleDef, DEFAULT_DELAY, ROLE};
use iron_domain::Value;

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
        entries.iter().filter_map(|rule| self.rule(file, &base, rule, def)).collect()
    }

    fn rule(&mut self, file: &str, base: &str, rule: &Entry, def: Option<&CommandDef>) -> Option<NamedRule> {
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
        let when = match get("when") {
            Some(node) => self.condition(file, &format!("{path}.when"), node),
            None => {
                let hint = "Add `when:` — a bool expression over tags, such as \"zone_1.air_temperature > 28\".";
                self.report(diag::RULE, file, &path, rule.key_span, "a rule needs `when`", hint);
                None
            }
        };
        let until = get("until").and_then(|node| self.condition(file, &format!("{path}.until"), node));
        let value = match get("value") {
            Some(node) => self.literal(file, &format!("{path}.value"), node, def),
            None => {
                let hint = "Add `value:` — what the rule sends when it becomes active.";
                self.report(diag::RULE, file, &path, rule.key_span, "a rule needs `value`", hint);
                None
            }
        };
        let release = get("release").and_then(|node| self.literal(file, &format!("{path}.release"), node, def));
        let delay = |name: &str| get(name).and_then(Node::as_millis).unwrap_or(DEFAULT_DELAY);
        let def = RuleDef { when: when?, until, on_delay: delay("on_delay"), off_delay: delay("off_delay"), value: value?, release };
        Some(NamedRule { name: rule.key.clone(), def })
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
