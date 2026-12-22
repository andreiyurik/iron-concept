use super::origin::EXPANDED;
use super::Validator;
use crate::diag::{self, Rule};
use crate::yaml::Span;

#[derive(Clone)]
pub(super) struct RuleWrite {
    pub(super) file: String,
    pub(super) path: String,
    pub(super) span: Span,
    pub(super) value: f64,
}

struct Reach {
    max_step: f64,
    tolerance: f64,
    readable: (f64, f64),
    feedback_tag: String,
}

struct Finding {
    rule: Rule,
    write: RuleWrite,
    message: String,
    hint: String,
}

fn nearest(values: &[f64], to: f64) -> Option<f64> {
    values.iter().copied().min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs()))
}

impl Reach {
    fn unreachable(&self, writes: &[RuleWrite]) -> Option<Finding> {
        let mut waiting: Vec<&RuleWrite> = writes.iter().collect();
        let mut reached = vec![waiting.first()?.value];
        waiting.remove(0);
        while let Some(next) = waiting.iter().position(|w| reached.iter().any(|r| (w.value - r).abs() <= self.max_step + self.tolerance)) {
            reached.push(waiting.remove(next).value);
        }
        let write = (*waiting.first()?).clone();
        let from = nearest(&reached, write.value)?;
        let step = (write.value - from).abs();
        Some(Finding {
            rule: diag::RULE_STUCK,
            message: format!(
                "the rules of this command cannot move it between {from} and {}: the step is {step}, `max_step` is {}, so the command is refused",
                write.value, self.max_step
            ),
            hint: format!("A rule sends its value in one step. Raise max_step to at least {step}, or bring the rules' values within max_step of each other."),
            write,
        })
    }

    fn position_dependent(&self, write: &RuleWrite) -> Option<Finding> {
        let (low, high) = (write.value - self.max_step, write.value + self.max_step);
        let refused: Vec<String> =
            [(self.readable.0 < low).then(|| format!("below {low}")), (self.readable.1 > high).then(|| format!("above {high}"))]
                .into_iter()
                .flatten()
                .collect();
        if refused.is_empty() {
            return None;
        }
        let refused_everywhere = low > self.readable.1 || high < self.readable.0;
        let (rule, hint) = if refused_everywhere {
            let hint = format!("Choose a value {} can read: its range is [{}, {}].", self.feedback_tag, self.readable.0, self.readable.1);
            (diag::RULE_STUCK, hint)
        } else {
            let farthest = (write.value - self.readable.0).abs().max((write.value - self.readable.1).abs());
            let hint = format!(
                "A refused rule does not retry; it raises the priority-1 alarm `failed` (command-path.md). If the rule must work wherever the equipment was left, raise max_step to at least {farthest} or remove it; `limits` still bounds every write."
            );
            (diag::RULE_MAY_BE_REFUSED, hint)
        };
        Some(Finding {
            rule,
            hint,
            write: write.clone(),
            message: format!(
                "`max_step` {} refuses this {} while {} reads {}",
                self.max_step,
                write.value,
                self.feedback_tag,
                refused.join(" or ")
            ),
        })
    }
}

impl Validator<'_> {
    fn span_to_change(&self, command: &str, write: &RuleWrite) -> Span {
        let decided_by_instance = |span: &Span| write.file == EXPANDED && self.decided_by_instance(*span);
        let max_step = self.max_step_spans.get(command).copied();
        [Some(write.span), max_step].into_iter().flatten().find(decided_by_instance).unwrap_or(write.span)
    }

    pub(super) fn check_rule_reach(&mut self) {
        let mut found = Vec::new();
        for (command, writes) in &self.rule_writes {
            let Some(def) = self.project.commands.get(command.as_str()).map(|c| &c.def) else { continue };
            let (Some(max_step), Some(tag)) = (def.max_step, &def.feedback_tag) else { continue };
            let Some(readable) = self.project.tags.get(tag).and_then(|t| t.range) else { continue };
            let reach = Reach { max_step, tolerance: def.tolerance(), readable, feedback_tag: tag.to_string() };
            match reach.unreachable(writes) {
                Some(stuck) => found.push((command.clone(), stuck)),
                None => found.extend(writes.iter().filter_map(|w| Some((command.clone(), reach.position_dependent(w)?)))),
            }
        }
        for (command, Finding { rule, write, message, hint }) in found {
            let span = self.span_to_change(&command, &write);
            self.report(rule, &write.file, &write.path, span, &message, &hint);
        }
    }
}
