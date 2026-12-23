use super::{Pending, Validator};
use crate::diag::{self, Rule};
use crate::yaml::Node;
use iron_domain::expr::{self, ErrorKind, Expr, Type};
use iron_domain::path::TagPath;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
enum Visit {
    OnStack,
    Done,
}

impl Validator<'_> {
    pub(super) fn expression(&mut self, file: &str, path: &str, node: &Node) -> Option<Expr> {
        let parsed = node.as_str().ok_or_else(|| "an expression must be text".to_string());
        match parsed.and_then(|text| expr::parse(text).map_err(|e| e.message)) {
            Ok(e) => Some(e),
            Err(message) => {
                let quoted = node.as_str().is_some_and(|text| text.starts_with(['"', '\'']));
                let word = node.as_str().and_then(expr::word_for_an_operator);
                let hint = match word {
                    _ if quoted => "Give the expression itself, such as site.level > 5, without quotes in the value.".to_string(),
                    Some((word, operator)) => {
                        format!("Write `{operator}` in place of `{word}`: the logical operators are `&&`, `||`, and `!`.")
                    }
                    None => "See docs/specs/expressions.md for the grammar and the list of functions.".to_string(),
                };
                self.report(diag::EXPR_SYNTAX, file, path, node.span, &message, &hint);
                None
            }
        }
    }

    pub(super) fn check_expressions(&mut self) {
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

    pub(super) fn order_derived(&mut self) {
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
}
